//! ISO-TP (ISO 15765-2) in software, for adapters that only send and receive
//! raw CAN frames. Extended addressing and messages over 4095 bytes are not
//! supported.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::comm_api::{CanFrame, ComServerError, FilterType, ISO15765Data};

const MAX_MESSAGE_SIZE: usize = 0xFFF;
/// Time to wait for a flow control frame (N_Bs).
const FLOW_CONTROL_TIMEOUT: Duration = Duration::from_millis(1000);
/// Time to wait for the next consecutive frame (N_Cr).
const CONSECUTIVE_FRAME_TIMEOUT: Duration = Duration::from_millis(1000);
/// Number of successive wait frames to accept from the ECU.
const MAX_WAIT_FRAMES: u32 = 10;

const FLOW_CONTINUE: u8 = 0;
const FLOW_WAIT: u8 = 1;
const FLOW_OVERFLOW: u8 = 2;

type Result<T> = std::result::Result<T, ComServerError>;

/// Sends and receives raw CAN frames.
pub trait CanLink {
    fn send_frame(&self, frame: &CanFrame) -> Result<()>;

    /// Returns None if no frame arrives within the timeout.
    fn receive_frame(&self, timeout: Duration) -> Result<Option<CanFrame>>;
}

#[derive(Debug, Clone, Copy)]
struct FlowControl {
    id: u32,
    status: u8,
    block_size: u8,
    separation_time: Duration,
}

/// A segmented message that is being received.
#[derive(Debug)]
struct Reception {
    data: Vec<u8>,
    size: usize,
    sequence_number: u8,
    frames_in_block: u8,
    last_frame: Instant,
}

#[derive(Debug)]
struct Filter {
    idx: u32,
    id: u32,
    mask: u32,
    flow_control_id: u32,
}

#[derive(Debug, Default)]
pub struct IsoTpChannel {
    separation_time_min: u8,
    block_size: u8,
    filters: Vec<Filter>,
    next_filter_idx: u32,
    receptions: HashMap<u32, Reception>,
    received: VecDeque<ISO15765Data>,
}

impl IsoTpChannel {
    /// Sets the values sent to the ECU in flow control frames.
    pub fn set_params(&mut self, separation_time_min: u8, block_size: u8) {
        self.separation_time_min = separation_time_min;
        self.block_size = block_size;
    }

    pub fn add_filter(&mut self, filter: FilterType) -> Result<u32> {
        if let FilterType::IsoTP { id, mask, fc } = filter {
            let idx = self.next_filter_idx;
            self.next_filter_idx += 1;
            self.filters.push(Filter {
                idx,
                id,
                mask,
                flow_control_id: fc,
            });
            Ok(idx)
        } else {
            Err(create_error("Cannot apply a pass/block filter to ISO-TP"))
        }
    }

    pub fn remove_filter(&mut self, idx: u32) {
        self.filters.retain(|f| f.idx != idx);
    }

    /// Discards received messages and unfinished receptions.
    pub fn clear(&mut self) {
        self.receptions.clear();
        self.received.clear();
    }

    pub fn send(&mut self, link: &dyn CanLink, message: &ISO15765Data) -> Result<()> {
        let data = &message.data;
        if data.is_empty() || data.len() > MAX_MESSAGE_SIZE {
            return Err(create_error("Invalid ISO-TP message size"));
        }
        if data.len() <= 7 {
            let mut frame = vec![data.len() as u8];
            frame.extend_from_slice(data);
            return link.send_frame(&create_frame(message.id, frame, message.pad_frame));
        }

        if !self.filters.iter().any(|f| f.flow_control_id == message.id) {
            return Err(create_error("No ISO-TP filter for this ID"));
        }

        let mut frame = vec![0x10 | (data.len() >> 8) as u8, data.len() as u8];
        frame.extend_from_slice(&data[..6]);
        link.send_frame(&create_frame(message.id, frame, message.pad_frame))?;

        let mut flow_control = self.wait_for_flow_control(link, message.id)?;
        let mut frames_in_block = 0;
        let mut chunks = data[6..].chunks(7).enumerate().peekable();
        while let Some((i, chunk)) = chunks.next() {
            let mut frame = vec![0x20 | ((i + 1) & 0x0F) as u8];
            frame.extend_from_slice(chunk);
            link.send_frame(&create_frame(message.id, frame, message.pad_frame))?;
            if chunks.peek().is_none() {
                break;
            }

            frames_in_block += 1;
            if flow_control.block_size != 0 && frames_in_block == flow_control.block_size as u32 {
                flow_control = self.wait_for_flow_control(link, message.id)?;
                frames_in_block = 0;
            } else {
                std::thread::sleep(flow_control.separation_time);
            }
        }
        Ok(())
    }

    /// Returns up to max_msgs messages. A message that is still being received
    /// when the timeout expires is completed first, unless the timeout is 0.
    pub fn read(
        &mut self,
        link: &dyn CanLink,
        timeout: Duration,
        max_msgs: usize,
    ) -> Result<Vec<ISO15765Data>> {
        let end = Instant::now() + timeout;
        while self.received.len() < max_msgs {
            let mut deadline = end;
            if timeout > Duration::from_millis(0) {
                for reception in self.receptions.values() {
                    deadline = deadline.max(reception.last_frame + CONSECUTIVE_FRAME_TIMEOUT);
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            match link.receive_frame(remaining)? {
                Some(frame) => {
                    self.handle_frame(link, &frame)?;
                }
                None => break,
            }
        }
        let count = max_msgs.min(self.received.len());
        Ok(self.received.drain(..count).collect())
    }

    fn wait_for_flow_control(&mut self, link: &dyn CanLink, send_id: u32) -> Result<FlowControl> {
        let mut wait_frames = 0;
        let mut deadline = Instant::now() + FLOW_CONTROL_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let frame = match link.receive_frame(remaining)? {
                Some(frame) => frame,
                None => return Err(create_error("Timeout waiting for ISO-TP flow control")),
            };
            let flow_control = match self.handle_frame(link, &frame)? {
                Some(flow_control) if flow_control.id == send_id => flow_control,
                _ => continue,
            };
            match flow_control.status {
                FLOW_CONTINUE => return Ok(flow_control),
                FLOW_WAIT if wait_frames < MAX_WAIT_FRAMES => {
                    wait_frames += 1;
                    deadline = Instant::now() + FLOW_CONTROL_TIMEOUT;
                }
                FLOW_WAIT => return Err(create_error("Too many ISO-TP wait frames")),
                FLOW_OVERFLOW => return Err(create_error("ISO-TP message too large for ECU")),
                _ => return Err(create_error("Invalid ISO-TP flow status")),
            }
        }
    }

    /// Returns the content of the frame if it is a flow control frame.
    fn handle_frame(
        &mut self,
        link: &dyn CanLink,
        frame: &CanFrame,
    ) -> Result<Option<FlowControl>> {
        let flow_control_id = match self
            .filters
            .iter()
            .find(|f| frame.id & f.mask == f.id & f.mask)
        {
            Some(filter) => filter.flow_control_id,
            None => return Ok(None),
        };
        let data = frame.get_data();
        if data.is_empty() {
            return Ok(None);
        }

        match data[0] >> 4 {
            0 => {
                let size = (data[0] & 0x0F) as usize;
                if size > 0 && size < data.len() {
                    self.receptions.remove(&frame.id);
                    self.push_received(frame.id, data[1..=size].to_vec());
                }
            }
            1 if data.len() == 8 => {
                let size = ((data[0] & 0x0F) as usize) << 8 | data[1] as usize;
                if size > 7 {
                    self.receptions.insert(
                        frame.id,
                        Reception {
                            data: data[2..].to_vec(),
                            size,
                            sequence_number: 1,
                            frames_in_block: 0,
                            last_frame: Instant::now(),
                        },
                    );
                    self.send_flow_control(link, flow_control_id)?;
                }
            }
            2 => self.handle_consecutive_frame(link, frame, flow_control_id)?,
            3 if data.len() >= 3 => {
                return Ok(Some(FlowControl {
                    id: flow_control_id,
                    status: data[0] & 0x0F,
                    block_size: data[1],
                    separation_time: decode_separation_time(data[2]),
                }))
            }
            _ => {}
        }
        Ok(None)
    }

    fn handle_consecutive_frame(
        &mut self,
        link: &dyn CanLink,
        frame: &CanFrame,
        flow_control_id: u32,
    ) -> Result<()> {
        let data = frame.get_data();
        let mut reception = match self.receptions.remove(&frame.id) {
            Some(reception) => reception,
            None => return Ok(()),
        };
        if data[0] & 0x0F != reception.sequence_number {
            // A frame got lost, so the message cannot be completed.
            return Ok(());
        }

        let missing = reception.size - reception.data.len();
        let count = missing.min(data.len() - 1);
        reception.data.extend_from_slice(&data[1..=count]);
        if reception.data.len() == reception.size {
            self.push_received(frame.id, reception.data);
            return Ok(());
        }

        reception.sequence_number = (reception.sequence_number + 1) & 0x0F;
        reception.frames_in_block += 1;
        reception.last_frame = Instant::now();
        let is_block_complete = reception.frames_in_block == self.block_size;
        if self.block_size == 0 || is_block_complete {
            reception.frames_in_block = 0;
        }
        self.receptions.insert(frame.id, reception);
        if is_block_complete {
            self.send_flow_control(link, flow_control_id)?;
        }
        Ok(())
    }

    fn send_flow_control(&self, link: &dyn CanLink, id: u32) -> Result<()> {
        let data = vec![
            0x30 | FLOW_CONTINUE,
            self.block_size,
            self.separation_time_min,
        ];
        link.send_frame(&create_frame(id, data, true))
    }

    fn push_received(&mut self, id: u32, data: Vec<u8>) {
        self.received.push_back(ISO15765Data {
            id,
            data,
            pad_frame: false,
            ext_addressing: false,
        });
    }
}

fn create_frame(id: u32, mut data: Vec<u8>, pad_frame: bool) -> CanFrame {
    if pad_frame {
        data.resize(8, 0);
    }
    CanFrame::new(id, &data)
}

fn decode_separation_time(value: u8) -> Duration {
    match value {
        0..=0x7F => Duration::from_millis(value as u64),
        0xF1..=0xF9 => Duration::from_micros((value - 0xF0) as u64 * 100),
        // The standard asks for the longest time if the value is reserved.
        _ => Duration::from_millis(0x7F),
    }
}

fn create_error(desc: &str) -> ComServerError {
    ComServerError {
        err_code: 99,
        err_desc: desc.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const SEND_ID: u32 = 0x7E0;
    const RECV_ID: u32 = 0x7E8;

    /// Returns the queued frames, and never waits.
    #[derive(Default)]
    struct FakeLink {
        incoming: RefCell<VecDeque<CanFrame>>,
        sent: RefCell<Vec<CanFrame>>,
    }

    impl FakeLink {
        fn new(incoming: &[&[u8]]) -> Self {
            Self {
                incoming: RefCell::new(
                    incoming.iter().map(|d| CanFrame::new(RECV_ID, d)).collect(),
                ),
                sent: Default::default(),
            }
        }

        fn get_sent(&self) -> Vec<Vec<u8>> {
            self.sent
                .borrow()
                .iter()
                .map(|f| {
                    assert_eq!(f.id, SEND_ID);
                    f.get_data().to_vec()
                })
                .collect()
        }
    }

    impl CanLink for FakeLink {
        fn send_frame(&self, frame: &CanFrame) -> Result<()> {
            self.sent.borrow_mut().push(*frame);
            Ok(())
        }

        fn receive_frame(&self, _timeout: Duration) -> Result<Option<CanFrame>> {
            Ok(self.incoming.borrow_mut().pop_front())
        }
    }

    fn create_channel(block_size: u8) -> IsoTpChannel {
        let mut channel = IsoTpChannel::default();
        channel.set_params(20, block_size);
        channel
            .add_filter(FilterType::IsoTP {
                id: RECV_ID,
                mask: 0xFFFF,
                fc: SEND_ID,
            })
            .unwrap();
        channel
    }

    fn create_message(size: u8, pad_frame: bool) -> ISO15765Data {
        ISO15765Data {
            id: SEND_ID,
            data: (0..size).collect(),
            pad_frame,
            ext_addressing: false,
        }
    }

    fn read_one(channel: &mut IsoTpChannel, link: &FakeLink) -> Option<Vec<u8>> {
        let mut messages = channel.read(link, Duration::from_millis(10), 1).unwrap();
        messages.pop().map(|m| {
            assert_eq!(m.id, RECV_ID);
            m.data
        })
    }

    #[test]
    fn sends_single_frame() {
        let link = FakeLink::default();
        let mut channel = create_channel(8);
        channel.send(&link, &create_message(2, false)).unwrap();
        channel.send(&link, &create_message(2, true)).unwrap();
        assert_eq!(
            link.get_sent(),
            vec![vec![2, 0, 1], vec![2, 0, 1, 0, 0, 0, 0, 0]]
        );
    }

    #[test]
    fn sends_segmented_message_in_blocks() {
        let link = FakeLink::new(&[&[0x31, 0, 0], &[0x30, 2, 0], &[0x30, 0, 0xF1]]);
        create_channel(8)
            .send(&link, &create_message(28, true))
            .unwrap();
        assert_eq!(
            link.get_sent(),
            vec![
                vec![0x10, 28, 0, 1, 2, 3, 4, 5],
                vec![0x21, 6, 7, 8, 9, 10, 11, 12],
                vec![0x22, 13, 14, 15, 16, 17, 18, 19],
                vec![0x23, 20, 21, 22, 23, 24, 25, 26],
                vec![0x24, 27, 0, 0, 0, 0, 0, 0],
            ]
        );
        assert!(link.incoming.borrow().is_empty());
    }

    #[test]
    fn stops_without_flow_control() {
        let mut channel = create_channel(8);
        let message = create_message(20, true);
        for incoming in [vec![], vec![&[0x32u8, 0, 0][..]]].iter() {
            let link = FakeLink::new(incoming);
            assert!(channel.send(&link, &message).is_err());
            assert_eq!(link.get_sent().len(), 1);
        }
    }

    #[test]
    fn rejects_invalid_messages() {
        let link = FakeLink::default();
        let mut channel = create_channel(8);
        let mut message = create_message(0, true);
        assert!(channel.send(&link, &message).is_err());
        message.data = vec![0; MAX_MESSAGE_SIZE + 1];
        assert!(channel.send(&link, &message).is_err());
        assert!(link.get_sent().is_empty());
    }

    #[test]
    fn receives_single_frame() {
        let link = FakeLink::new(&[&[], &[0x05, 1], &[0x02, 0x7E, 0x00, 0xAA, 0xAA]]);
        assert_eq!(
            read_one(&mut create_channel(8), &link),
            Some(vec![0x7E, 0x00])
        );
    }

    #[test]
    fn ignores_other_ids() {
        let link = FakeLink::default();
        link.incoming
            .borrow_mut()
            .push_back(CanFrame::new(0x7E9, &[1, 2]));
        assert_eq!(read_one(&mut create_channel(8), &link), None);
    }

    #[test]
    fn receives_segmented_message() {
        // The size makes the sequence number wrap around.
        let expected: Vec<u8> = (0..130).collect();
        let mut frames = vec![vec![0x10, 130]];
        frames[0].extend_from_slice(&expected[..6]);
        for (i, chunk) in expected[6..].chunks(7).enumerate() {
            let mut frame = vec![0x20 | ((i + 1) & 0x0F) as u8];
            frame.extend_from_slice(chunk);
            frame.resize(8, 0xAA);
            frames.push(frame);
        }
        let incoming: Vec<&[u8]> = frames.iter().map(|f| f.as_slice()).collect();

        // There are 18 consecutive frames.
        for (block_size, flow_control_frames) in [(0, 1), (8, 3), (9, 2)].iter() {
            let link = FakeLink::new(&incoming);
            let mut channel = create_channel(*block_size);
            assert_eq!(read_one(&mut channel, &link), Some(expected.clone()));
            assert_eq!(
                link.get_sent(),
                vec![vec![0x30, *block_size, 20, 0, 0, 0, 0, 0]; *flow_control_frames]
            );
        }
    }

    #[test]
    fn drops_message_with_lost_frame() {
        let link = FakeLink::new(&[
            &[0x10, 20, 0, 1, 2, 3, 4, 5],
            &[0x22, 13, 14, 15, 16, 17, 18, 19],
            &[0x01, 0x42],
        ]);
        assert_eq!(read_one(&mut create_channel(8), &link), Some(vec![0x42]));
    }

    #[test]
    fn keeps_messages_received_while_sending() {
        let link = FakeLink::new(&[&[0x01, 0x42], &[0x30, 0, 0]]);
        let mut channel = create_channel(8);
        channel.send(&link, &create_message(10, true)).unwrap();
        assert_eq!(read_one(&mut channel, &link), Some(vec![0x42]));
    }

    #[test]
    fn decodes_separation_time() {
        assert_eq!(decode_separation_time(20), Duration::from_millis(20));
        assert_eq!(decode_separation_time(0xF5), Duration::from_micros(500));
        assert_eq!(decode_separation_time(0x80), Duration::from_millis(127));
    }
}
