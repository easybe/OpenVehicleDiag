use std::{fs, fs::File, io::Read};

use common::schema::OvdECU;
use iced::widget::{Column, Row};
use iced::{Alignment, Element, Length, Subscription};

use crate::{
    commapi::comm_api::{ComServer, ISO15765Config},
    themes::{
        button_outlined, picklist, text, text_input, title_text, ButtonType, TextType, TitleSize,
    },
};

use super::{
    diag_home::{ECUDiagSettings, VehicleECUList},
    diag_session::{DiagMessageTrait, DiagSession, SessionMsg, SessionType},
};

#[derive(Debug, Clone)]
pub enum DiagManualMessage {
    LaunchFileBrowser,
    PickECU(ECUDiagSettings),
    PickJSON(String),
    LaunchKWP,
    LaunchKWPCustom,
    LaunchUDS,
    LaunchUDSCustom,
    LaunchCustom,
    LaunchCustomCustom,
    Session(SessionMsg),

    //User input queues
    SendIDEnter(String),
    RecvIDEnter(String),
    SepEnter(String),
    BsEnter(String),
}

#[derive(Debug, Clone)]
pub struct DiagManual {
    server: Box<dyn ComServer>,
    car: Option<VehicleECUList>,
    status: String,
    curr_ecu: Option<ECUDiagSettings>,
    session: Option<DiagSession>,
    json_ecus: Vec<OvdECU>,

    // Input for custom session!
    str_send_id: String,
    str_recv_id: String,
    str_bs: String,
    str_sep: String,
}

impl DiagManual {
    pub(crate) fn new(server: Box<dyn ComServer>) -> Self {
        Self {
            server,
            car: None,
            status: "".into(),
            curr_ecu: None,
            session: None,
            json_ecus: Self::load_json_ecus(),
            str_send_id: Default::default(),
            str_recv_id: Default::default(),
            str_bs: Default::default(),
            str_sep: Default::default(),
        }
    }

    /// Loads the ECU JSON files in the `ecus` directory, sorted by description.
    /// The directory is relative to the current directory. Files that are not
    /// ECU JSON files are skipped.
    fn load_json_ecus() -> Vec<OvdECU> {
        let mut ecus = Vec::new();
        if let Ok(entries) = fs::read_dir("ecus") {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().map_or(true, |e| e != "json") {
                    continue;
                }
                let Ok(json) = fs::read_to_string(&path) else {
                    continue;
                };
                if let Ok(ecu) = serde_json::from_str::<OvdECU>(&json) {
                    ecus.push(ecu);
                }
            }
        }
        ecus.sort_by(|a, b| a.description.cmp(&b.description));
        ecus
    }

    fn launch_json_session(&mut self, ecu: OvdECU) {
        self.car = None;
        if ecu.connections.len() == 1 {
            let con = ecu.connections[0].clone();
            self.launch_diag_session(SessionType::JSON(ecu, con), false)
        } else {
            self.status = format!("TODO - Multiple connection dialog!")
        }
    }

    pub fn subscription(&self) -> Subscription<DiagManualMessage> {
        if let Some(ref session) = self.session {
            session.subscription().map(DiagManualMessage::Session)
        } else {
            Subscription::none()
        }
    }

    pub fn update(&mut self, msg: &DiagManualMessage) -> Option<DiagManualMessage> {
        // If session is active, all calls get re-directed to the active diag session
        if let Some(ref mut session) = self.session {
            if let DiagManualMessage::Session(m) = msg {
                if m.is_back() {
                    self.session.take();
                    return None;
                } else {
                    return session.update(m).map(DiagManualMessage::Session);
                }
            }
        }
        match msg {
            DiagManualMessage::LaunchFileBrowser => {
                if let nfd::Response::Okay(f_path) =
                    nfd::open_file_dialog(Some("json"), None).unwrap_or(nfd::Response::Cancel)
                {
                    if let Ok(mut file) = File::open(f_path) {
                        let mut str = "".into();
                        if file.read_to_string(&mut str).is_ok() {
                            if let Ok(car) = serde_json::from_str::<VehicleECUList>(&str) {
                                println!("Car save opened!");
                                self.curr_ecu = None;
                                self.car = Some(car)
                            } else if let Ok(ecu) = serde_json::from_str::<OvdECU>(&str) {
                                self.launch_json_session(ecu)
                            } else {
                                self.status = format!("Error processing input file!")
                            }
                        } else {
                            self.status = format!("Error reading input file!")
                        }
                    } else {
                        self.status = "Error loading save file".into()
                    }
                }
            }
            DiagManualMessage::PickECU(e) => self.curr_ecu = Some(e.clone()),
            DiagManualMessage::PickJSON(description) => {
                if let Some(ecu) = self.json_ecus.iter().find(|e| &e.description == description) {
                    self.launch_json_session(ecu.clone())
                }
            }
            DiagManualMessage::LaunchKWP => self.launch_diag_session(SessionType::KWP, false),
            DiagManualMessage::LaunchUDS => self.launch_diag_session(SessionType::UDS, false),
            DiagManualMessage::LaunchCustom => self.launch_diag_session(SessionType::Custom, false),
            DiagManualMessage::LaunchKWPCustom => self.launch_diag_session(SessionType::KWP, true),
            DiagManualMessage::LaunchUDSCustom => self.launch_diag_session(SessionType::UDS, true),
            DiagManualMessage::LaunchCustomCustom => {
                self.launch_diag_session(SessionType::Custom, true)
            }
            DiagManualMessage::BsEnter(s) => {
                if s.is_empty() {
                    self.status.clear();
                    self.str_bs.clear();
                } else {
                    match s.parse::<u32>() {
                        Ok(_) => {
                            self.status.clear();
                            self.str_bs = s.clone();
                        }
                        Err(_) => self.status = format!("{} is not a number", s),
                    }
                }
            }
            DiagManualMessage::SendIDEnter(s) => {
                if s.is_empty() {
                    self.status.clear();
                    self.str_send_id.clear();
                } else {
                    match hex::decode(s) {
                        Err(e) if e == hex::FromHexError::OddLength => {
                            self.status.clear();
                            self.str_send_id = s.clone();
                            self.status = "Require even number of characters".into()
                        }
                        Ok(_) => {
                            self.status.clear();
                            self.str_send_id = s.clone();
                        }
                        Err(_) => self.status = format!("{} is not a hex number", s),
                    }
                }
            }
            DiagManualMessage::RecvIDEnter(s) => {
                if s.is_empty() {
                    self.status.clear();
                    self.str_recv_id.clear();
                } else {
                    match hex::decode(s) {
                        Err(e) if e == hex::FromHexError::OddLength => {
                            self.status.clear();
                            self.str_recv_id = s.clone();
                            self.status = "Require even number of characters".into()
                        }
                        Ok(_) => {
                            self.status.clear();
                            self.str_recv_id = s.clone();
                        }
                        Err(_) => self.status = format!("{} is not a hex number", s),
                    }
                }
            }
            DiagManualMessage::SepEnter(s) => {
                if s.is_empty() {
                    self.status.clear();
                    self.str_sep.clear();
                } else {
                    match s.parse::<u32>() {
                        Ok(_) => {
                            self.status.clear();
                            self.str_sep = s.clone();
                        }
                        Err(_) => self.status = format!("{} is not a number", s),
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn decode_string_hex(s: &str) -> Option<u32> {
        if s.is_empty() {
            return None;
        }
        match hex::decode(s) {
            Ok(res) => {
                if res.len() == 1 {
                    Some(res[0] as u32)
                } else if res.len() == 2 {
                    Some(((res[0] as u16) << 8 | res[1] as u16) as u32)
                } else if res.len() >= 4 {
                    // 4 or more
                    Some(
                        (res[0] as u32) << 24
                            | (res[1] as u32) << 16
                            | (res[2] as u32) << 8
                            | (res[3] as u32),
                    )
                } else {
                    None
                }
            }
            Err(_) => None,
        }
    }

    fn decode_string_int(s: &str) -> Option<u32> {
        match s.parse::<u32>() {
            Ok(i) => Some(i),
            Err(_) => None,
        }
    }

    pub fn launch_diag_session(&mut self, session_type: SessionType, use_custom: bool) {
        if self.session.is_some() {
            self.status = "Error. Diagnostic session already in progress??".into(); // How did this happen??
            return;
        }

        if let SessionType::JSON(_, _) = &session_type {
            match DiagSession::new(&session_type, self.server.clone(), None) {
                Ok(session) => self.session = Some(session),
                Err(e) => self.status = format!("Error init diag session: {}", e.get_description()),
            }
        } else if use_custom {
            let cfg = ISO15765Config {
                baud: 500000,
                send_id: Self::decode_string_hex(&self.str_send_id).unwrap(),
                recv_id: Self::decode_string_hex(&self.str_recv_id).unwrap(),
                block_size: Self::decode_string_int(&self.str_bs).unwrap(),
                sep_time: Self::decode_string_int(&self.str_sep).unwrap(),
                use_ext_isotp: false,
                use_ext_can: false,
            };
            match DiagSession::new(&session_type, self.server.clone(), Some(cfg)) {
                Ok(session) => self.session = Some(session),
                Err(e) => self.status = format!("Error init diag session: {}", e.get_description()),
            }
        } else if let Some(ecu) = &self.curr_ecu {
            let cfg = ISO15765Config {
                baud: 500000,
                send_id: ecu.send_id,
                recv_id: ecu.flow_control_id,
                block_size: ecu.block_size,
                sep_time: ecu.sep_time_ms,
                use_ext_isotp: false,
                use_ext_can: false,
            };
            match DiagSession::new(&session_type, self.server.clone(), Some(cfg)) {
                Ok(session) => self.session = Some(session),
                Err(e) => self.status = format!("Error init diag session: {}", e.get_description()),
            }
        } else {
            self.status = "Error. No ECU selected?".into(); // How did this happen??
        }
    }

    pub fn view(&self) -> Element<'_, DiagManualMessage> {
        if let Some(ref session) = self.session {
            return session.view().map(DiagManualMessage::Session);
        }
        let mut view = Column::new()
            .padding(20)
            .spacing(20)
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .push(title_text(
                "Load a save file or ECU JSON file to get started",
                TitleSize::P3,
            ));

        view = view.push(
            button_outlined("Load save / ECU JSON file", ButtonType::Success)
                .on_press(DiagManualMessage::LaunchFileBrowser),
        );

        if !self.json_ecus.is_empty() {
            let descriptions: Vec<String> =
                self.json_ecus.iter().map(|e| e.description.clone()).collect();
            view = view.push(
                picklist(descriptions, None, DiagManualMessage::PickJSON)
                    .placeholder("Pick an ECU JSON file from the ecus directory"),
            );
        }

        if let Some(car) = &self.car {
            view = view.push(text(
                format!(
                    "Loaded car: {} {} ({})",
                    car.vehicle_brand, car.vehicle_name, car.vehicle_year
                )
                .as_str(),
                TextType::Normal,
            ));

            view = view.push(picklist(
                car.ecu_list.clone(),
                self.curr_ecu.clone(),
                DiagManualMessage::PickECU,
            ));

            if let Some(ecu) = &self.curr_ecu {
                let kwp_text = if ecu.kwp_support {
                    "Launch KWP2000 session"
                } else {
                    "KWP2000 not supported"
                };
                let mut kwp_btn =
                    button_outlined(kwp_text, ButtonType::Primary).width(Length::Fixed(250.0));
                if ecu.kwp_support {
                    kwp_btn = kwp_btn.on_press(DiagManualMessage::LaunchKWP);
                }

                let uds_text = if ecu.uds_support {
                    "Launch UDS session"
                } else {
                    "UDS not supported"
                };
                let mut uds_btn =
                    button_outlined(uds_text, ButtonType::Primary).width(Length::Fixed(250.0));
                if ecu.uds_support {
                    uds_btn = uds_btn.on_press(DiagManualMessage::LaunchUDS);
                }

                let custom_btn = button_outlined("Launch Custom session", ButtonType::Warning)
                    .on_press(DiagManualMessage::LaunchCustom)
                    .width(Length::Fixed(250.0));

                view = view.push(
                    Row::new()
                        .spacing(8)
                        .push(kwp_btn)
                        .push(uds_btn)
                        .push(custom_btn),
                );
            }
        }

        view = view.push(title_text(
            "Or specify manual ISO-TP Settings",
            TitleSize::P3,
        ));
        view = view.push(
            Row::new()
                .padding(5)
                .spacing(5)
                .width(Length::Fill)
                .align_y(Alignment::Center) // Row entry for user input
                .push(
                    Column::new()
                        .spacing(2)
                        .width(Length::FillPortion(1)) // First input column
                        .push(text("Send (FC) ID", TextType::Normal))
                        .push(text_input(
                            "Enter send ID (Hex)",
                            &self.str_send_id,
                            DiagManualMessage::SendIDEnter,
                        )),
                )
                .push(
                    Column::new()
                        .spacing(2)
                        .width(Length::FillPortion(1)) // Second input column
                        .push(text("Receive ID", TextType::Normal))
                        .push(text_input(
                            "Enter receive ID (Hex)",
                            &self.str_recv_id,
                            DiagManualMessage::RecvIDEnter,
                        )),
                )
                .push(
                    Column::new()
                        .spacing(2)
                        .width(Length::FillPortion(1)) // Third input column
                        .push(text("Separation time (ms)", TextType::Normal))
                        .push(text_input(
                            "Enter separation time",
                            &self.str_sep,
                            DiagManualMessage::SepEnter,
                        )),
                )
                .push(
                    Column::new()
                        .spacing(2)
                        .width(Length::FillPortion(1)) // Fourth input column
                        .push(text("Block size", TextType::Normal))
                        .push(text_input(
                            "Enter block size",
                            &self.str_bs,
                            DiagManualMessage::BsEnter,
                        )),
                ),
        );

        let send = Self::decode_string_hex(&self.str_send_id);
        let recv = Self::decode_string_hex(&self.str_recv_id);
        let bs = Self::decode_string_int(&self.str_bs);
        let sep = Self::decode_string_int(&self.str_sep);

        let can_launch = send.is_some() && recv.is_some() && bs.is_some() && sep.is_some();

        let mut kwp_btn_2 = button_outlined("Launch KWP2000 session", ButtonType::Primary)
            .width(Length::Fixed(250.0));
        if can_launch {
            kwp_btn_2 = kwp_btn_2.on_press(DiagManualMessage::LaunchKWPCustom);
        }

        let mut uds_btn_2 =
            button_outlined("Launch UDS session", ButtonType::Primary).width(Length::Fixed(250.0));
        if can_launch {
            uds_btn_2 = uds_btn_2.on_press(DiagManualMessage::LaunchUDSCustom);
        }

        let mut cust_btn_2 = button_outlined("Launch Custom session", ButtonType::Primary)
            .width(Length::Fixed(250.0));
        if can_launch {
            cust_btn_2 = cust_btn_2.on_press(DiagManualMessage::LaunchCustomCustom);
        }

        view = view.push(
            Row::new()
                .padding(5)
                .spacing(5)
                .push(kwp_btn_2)
                .push(uds_btn_2)
                .push(cust_btn_2),
        );

        view = view.push(text(&self.status, TextType::Danger));

        view.into()
    }
}
