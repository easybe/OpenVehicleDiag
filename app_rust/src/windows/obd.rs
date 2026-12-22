use crate::themes::{button_outlined, text, title_text, ButtonType, TextType, TitleSize};
use crate::{
    commapi::{
        comm_api::{Capability, ComServer},
        iface::{InterfaceConfig, InterfaceType, PayloadFlag, IFACE_CFG},
        protocols::{
            obd2::{service04::Service04, service09::Service09Data, ObdServer},
            DiagCfg, ProtocolServer,
        },
    },
    themes::button_coloured,
};
use iced::widget::{scrollable, Button, Column, Row, Space, Text};
use iced::{Alignment, Element, Length};

#[derive(Debug, Clone)]
pub enum OBDMessage {
    InitIsoTP,
    Disconnect,
    ChooseService(u8),
    ClearDtcs,
    RunTest(u8),
}

#[derive(Debug, Clone)]
pub struct OBDHome {
    server: Box<dyn ComServer>,
    obd_server: Option<ObdServer>,
    in_session: bool,
    s09_data: Service09Data,
    lines: Vec<String>,
    status: String,
    curr_service: u8,
}

impl OBDHome {
    pub(crate) fn new(server: Box<dyn ComServer>) -> Self {
        Self {
            server,
            obd_server: None,
            in_session: false,
            s09_data: Default::default(),
            lines: Vec::new(),
            status: String::new(),
            curr_service: 0,
        }
    }

    pub fn update(&mut self, msg: &OBDMessage) -> Option<OBDMessage> {
        match msg {
            OBDMessage::InitIsoTP => {
                // Try all the CAN IDs
                for test_id in [0x07E8, 0x07E9, 0x07E0].iter() {
                    let mut cfg = InterfaceConfig::new();
                    cfg.add_param(IFACE_CFG::BAUDRATE, 500_000);
                    cfg.add_param(IFACE_CFG::EXT_CAN_ADDR, 0);
                    cfg.add_param(IFACE_CFG::EXT_ISOTP_ADDR, 0);

                    let diag_cfg = DiagCfg {
                        send_id: 0x07DF,
                        recv_id: *test_id,
                        global_id: None,
                    };
                    if let Ok(server) = ObdServer::start_diag_session(
                        &self.server,
                        InterfaceType::IsoTp,
                        cfg,
                        Some(vec![PayloadFlag::ISOTP_PAD_FRAME]),
                        diag_cfg,
                    ) {
                        if let Ok(r) = server.req_service09(|x| Ok(x.get_everything(&server))) {
                            self.s09_data = r;
                        }
                        self.obd_server = Some(server);
                        self.in_session = true;
                        self.curr_service = 0; // Reset to landing page of OBD
                        println!("Found OBD receiver on address 0x{:04X}", test_id);
                        break;
                    }
                }
            }
            OBDMessage::Disconnect => {
                if self.obd_server.is_some() {
                    self.obd_server.take(); // Take and destroy
                    self.in_session = false;
                }
            }
            &OBDMessage::ChooseService(sid) => {
                self.curr_service = sid; // What service UI should we be in?
                self.status.clear();
                self.lines = self.read_service(sid);
            }
            OBDMessage::ClearDtcs => {
                if let Some(server) = &self.obd_server {
                    self.status = match Service04::clear_dtcs(server) {
                        Ok(()) => "Trouble codes cleared".into(),
                        Err(e) => e.get_text(),
                    };
                }
            }
            &OBDMessage::RunTest(tid) => {
                if let Some(server) = &self.obd_server {
                    if let Some(s08) = server.service08() {
                        self.status = match s08.run_test(server, tid) {
                            Ok(()) => format!("Test {:02X} started", tid),
                            Err(e) => e.get_text(),
                        };
                    }
                }
            }
        }
        None
    }

    /// Reads the data a service page shows, one line per value.
    fn read_service(&self, sid: u8) -> Vec<String> {
        let Some(server) = &self.obd_server else {
            return Vec::new();
        };
        match sid {
            0x01 => server.service01().map_or_else(Vec::new, |s| s.read_all(server)),
            0x02 => server.service02().map_or_else(Vec::new, |s| s.read_frame(server)),
            0x06 => server.service06().map_or_else(Vec::new, |s| s.read_results(server)),
            0x03 | 0x07 | 0x0A => match server.read_dtcs(sid) {
                Ok(dtcs) if dtcs.is_empty() => vec!["No trouble codes stored".into()],
                Ok(dtcs) => dtcs
                    .iter()
                    .map(|dtc| format!("{}: {}", dtc.error, ObdServer::get_dtc_desc(dtc)))
                    .collect(),
                Err(e) => vec![e.get_text()],
            },
            _ => Vec::new(),
        }
    }

    pub fn view(&self) -> Element<'_, OBDMessage> {
        if self.in_session {
            match self.curr_service {
                0x00 => self.create_main_ui(),
                0x09 => self.create_s09_ui(),
                sid => self.create_service_ui(sid),
            }
        } else {
            self.create_connect_ui()
        }
    }

    pub fn create_main_ui(&self) -> Element<'_, OBDMessage> {
        let mut row = Column::new()
            .padding(10)
            .spacing(10)
            .align_x(Alignment::Center);

        let mut support_list = self.obd_server.as_ref().unwrap().get_supported_services();
        support_list.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap());

        for (supported, pos, name) in support_list.iter().take(10) {
            let mut btn = button_outlined(name, ButtonType::Info);
            if supported == &true {
                btn = btn.on_press(OBDMessage::ChooseService(*pos as u8))
            }
            row = row.push(btn)
        }

        Column::new()
            .padding(10)
            .spacing(10)
            .push(title_text("OBD Diagnostics", TitleSize::P2))
            .push(
                button_outlined("Disconnect", ButtonType::Primary).on_press(OBDMessage::Disconnect),
            )
            .push(row)
            .into()
    }

    pub fn create_connect_ui(&self) -> Element<'_, OBDMessage> {
        let obd_btn = button_outlined("K-Line not implemented", ButtonType::Danger); // TODO Add K-LINE OBD
        let can_btn = match self.server.get_capabilities().supports_iso15765() {
            Capability::Yes => button_outlined("OBD over CANBUS", ButtonType::Danger)
                .on_press(OBDMessage::InitIsoTP),
            _ => Button::new(Text::new("No CANBUS Support on adapter")),
        };

        let mut btn_row = Row::new().padding(10).spacing(10);

        let mut connect_shown = false;
        if self.server.get_capabilities().supports_iso9141() == Capability::Yes {
            btn_row = btn_row.push(obd_btn);
            connect_shown = true;
        }
        if self.server.get_capabilities().supports_iso15765() == Capability::Yes {
            btn_row = btn_row.push(can_btn);
            connect_shown = true;
        }

        // No way to talk to OBD!!
        if !connect_shown {
            return Column::new()
                .padding(10)
                .spacing(10)
                .push(title_text("OBD Diagnostics", TitleSize::P2))
                .push(text(
                    "Unfortunately, your adapter does not support ISO9141 or ISO15765.",
                    TextType::Warning,
                ))
                .push(btn_row)
                .align_x(Alignment::Center)
                .into();
        }

        Column::new()
            .padding(10)
            .spacing(10)
            .push(title_text("OBD Diagnostics", TitleSize::P2))
            .push(Space::new().height(Length::Fixed(10.0)))
            .push(btn_row)
            .align_x(Alignment::Center)
            .into()
    }

    pub fn create_service_ui(&self, sid: u8) -> Element<'_, OBDMessage> {
        let title = match sid {
            0x01 => "Sensor data",
            0x02 => "Freeze frame data",
            0x03 => "Stored trouble codes",
            0x04 => "Clear trouble codes",
            0x06 => "On-board test results",
            0x07 => "Pending trouble codes",
            0x08 => "Control operation",
            _ => "Permanent trouble codes",
        };
        let mut column = Column::new()
            .spacing(5)
            .push(title_text(title, TitleSize::P3));

        match sid {
            0x01 | 0x02 | 0x06 => {
                column = column.push(
                    button_outlined("Refresh", ButtonType::Info)
                        .on_press(OBDMessage::ChooseService(sid)),
                );
            }
            0x04 => {
                column = column
                    .push(text(
                        "Clearing also resets the readiness monitors and the freeze frame data.",
                        TextType::Warning,
                    ))
                    .push(
                        button_outlined("Clear trouble codes", ButtonType::Danger)
                            .on_press(OBDMessage::ClearDtcs),
                    );
            }
            0x08 => {
                let tids = self
                    .obd_server
                    .as_ref()
                    .and_then(|s| s.service08())
                    .map_or(&[][..], |s| s.get_supported_tids());
                for &tid in tids {
                    let name = match tid {
                        0x01 => "Evaporative system leak test".to_string(),
                        _ => format!("Test {:02X}", tid),
                    };
                    column = column.push(
                        Row::new()
                            .spacing(10)
                            .align_y(Alignment::Center)
                            .push(text(&name, TextType::Normal))
                            .push(
                                button_outlined("Run", ButtonType::Warning)
                                    .on_press(OBDMessage::RunTest(tid)),
                            ),
                    );
                }
            }
            _ => {}
        }

        let mut lines = Column::new();
        for line in &self.lines {
            lines = lines.push(text(line, TextType::Normal));
        }
        column
            .push(scrollable(lines).height(Length::Fill))
            .push(text(&self.status, TextType::Normal))
            .push(self.add_back_button())
            .into()
    }

    pub fn create_s09_ui(&self) -> Element<'_, OBDMessage> {
        Column::new()
            .push(title_text("Vehicle information", TitleSize::P3))
            .push(text(
                format!("VIN: {}", self.s09_data.vin).as_str(),
                TextType::Normal,
            ))
            .push(text(
                format!("ECU Name: {}", self.s09_data.ecu_name).as_str(),
                TextType::Normal,
            ))
            .push(text(
                format!("Calibration ID: {}", self.s09_data.calibration_id).as_str(),
                TextType::Normal,
            ))
            .push(text(
                format!("CVNs: {:?}", self.s09_data.cvns).as_str(),
                TextType::Normal,
            ))
            .push(self.add_back_button())
            .into()
    }

    pub fn add_back_button(&self) -> Element<'_, OBDMessage> {
        button_coloured("Go back", ButtonType::Primary)
            .on_press(OBDMessage::ChooseService(0))
            .into()
    }
}
