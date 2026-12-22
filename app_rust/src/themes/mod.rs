pub mod elements;
pub mod images;
use iced::widget::{Button, Checkbox, Container, PickList, ProgressBar, Radio, Text, TextInput};
use iced::{Color, Element};
use std::borrow::Borrow;
use std::ops::RangeInclusive;

const BUTTON_RADIUS: f32 = 5.0;
const BUTTON_BORDER_WIDTH: f32 = 1.5;
const GREY: Color = Color {
    r: 0x75 as f32 / 255.0,
    g: 0x75 as f32 / 255.0,
    b: 0x75 as f32 / 255.0,
    a: 1.0,
};

const DARK_BG: Color = Color {
    r: 0x12 as f32 / 255.0,
    g: 0x12 as f32 / 255.0,
    b: 0x12 as f32 / 255.0,
    a: 1.0,
};

const WHITE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

static mut CURR_THEME: Style = Style::Dark;

static mut DEBUG: bool = false;

pub fn set_debug(state: bool) {
    unsafe { DEBUG = state }
}

pub fn is_debug() -> bool {
    unsafe { DEBUG }
}

#[derive(Debug, Copy, Clone, Ord, PartialOrd, Eq, PartialEq)]
pub enum Style {
    Light,
    Dark,
}

pub fn set_dark_theme() {
    unsafe { CURR_THEME = Style::Dark }
}

pub fn set_light_theme() {
    unsafe { CURR_THEME = Style::Light }
}

pub fn toggle_theme() {
    if *get_theme() == Style::Light {
        set_dark_theme()
    } else {
        set_light_theme()
    }
}

pub(crate) fn get_theme<'a>() -> &'a Style {
    unsafe { &*std::ptr::addr_of!(CURR_THEME) }
}

#[allow(dead_code)]
pub enum ButtonType {
    Primary,
    Secondary,
    Success,
    Danger,
    Warning,
    Info,
    Light,
    Dark,
}

#[allow(dead_code)]
#[derive(Debug, Copy, Clone)]
pub enum TextType {
    Success,
    Warning,
    Danger,
    Normal,
    Disabled,
}

impl TextType {
    pub(crate) fn get_colour(&self) -> Color {
        match &self {
            TextType::Success => ButtonType::Success.get_colour(),
            TextType::Warning => ButtonType::Warning.get_colour(),
            TextType::Danger => ButtonType::Danger.get_colour(),
            TextType::Disabled => GREY,
            TextType::Normal => {
                if *get_theme() == Style::Light {
                    DARK_BG
                } else {
                    WHITE
                }
            }
        }
    }
}

impl ButtonType {
    pub(crate) fn get_colour(&self) -> Color {
        match &self {
            ButtonType::Primary => Color::from_rgb8(0x0d, 0x6e, 0xfd),
            ButtonType::Secondary => Color::from_rgb8(0x66, 0x10, 0xf2),
            ButtonType::Success => Color::from_rgb8(0x00, 0xb7, 0x4a),
            ButtonType::Danger => Color::from_rgb8(0xf9, 0x31, 0x54),
            ButtonType::Warning => Color::from_rgb8(0xff, 0xa9, 0x00),
            ButtonType::Info => Color::from_rgb8(0x39, 0xc0, 0xed),
            ButtonType::Light => Color::from_rgb8(0xfb, 0xfb, 0xfb),
            ButtonType::Dark => Color::from_rgb8(0x26, 0x26, 0x26),
        }
    }
}

pub fn button_coloured<'a, T: Clone + 'a>(text: &str, btn_type: ButtonType) -> Button<'a, T> {
    let color = btn_type.get_colour();
    Button::new(Text::new(text.to_string()))
        .style(move |_, status| elements::button_style(color, false, status))
        .padding(8)
}

pub fn button_outlined<'a, T: Clone + 'a>(text: &str, btn_type: ButtonType) -> Button<'a, T> {
    let color = btn_type.get_colour();
    Button::new(Text::new(text.to_string()))
        .style(move |_, status| elements::button_style(color, true, status))
        .padding(8)
}

pub fn button_table<'a, T: Clone + 'a>(
    text: &str,
    btn_type: ButtonType,
    is_selected: bool,
) -> Button<'a, T> {
    let color = btn_type.get_colour();
    Button::new(Text::new(text.to_string()))
        .style(move |_, status| elements::button_table_style(color, is_selected, status))
}

pub fn checkbox<'a, T: Clone + 'a, F>(is_checked: bool, label: &str, on_click: F) -> Checkbox<'a, T>
where
    F: 'a + Fn(bool) -> T,
{
    Checkbox::new(is_checked)
        .label(label.to_string())
        .on_toggle(on_click)
        .style(elements::checkbox_style)
}

pub fn picklist<'a, T, L, Msg>(
    options: L,
    selected: Option<T>,
    on_selected: impl Fn(T) -> Msg + 'a,
) -> PickList<'a, T, L, T, Msg>
where
    T: ToString + PartialEq + Clone + 'a,
    L: Borrow<[T]> + 'a,
    Msg: Clone,
{
    PickList::new(options, selected, on_selected)
        .style(elements::pick_list_style)
        .menu_style(elements::menu_style)
        .padding(8)
}

pub fn container<'a, Msg, T>(contents: T) -> Container<'a, Msg>
where
    T: Into<Element<'a, Msg>>,
{
    Container::new(contents).style(elements::container_style)
}

pub fn radio_btn<'a, Msg: Clone, V, F>(
    value: V,
    label: impl Into<String>,
    selected: Option<V>,
    f: F,
    btn_t: ButtonType,
) -> Radio<'a, Msg>
where
    V: Eq + Copy,
    F: FnOnce(V) -> Msg,
{
    let color = btn_t.get_colour();
    Radio::new(label, value, selected, f)
        .style(move |_, status| elements::radio_style(color, status))
}

pub enum TitleSize {
    P1,
    P2,
    P3,
    P4,
}

pub fn title_text<'a>(text: &str, size: TitleSize) -> Text<'a> {
    Text::new(text.to_string()).size(match size {
        TitleSize::P1 => 60,
        TitleSize::P2 => 50,
        TitleSize::P3 => 40,
        TitleSize::P4 => 30,
    })
}

pub fn text<'a>(text: &str, txt_type: TextType) -> Text<'a> {
    Text::new(text.to_string()).color(txt_type.get_colour())
}

pub fn progress_bar<'a>(
    range: RangeInclusive<f32>,
    curr_value: f32,
    c_type: ButtonType,
) -> ProgressBar<'a> {
    let color = c_type.get_colour();
    ProgressBar::new(range, curr_value).style(move |_| elements::progress_bar_style(color))
}

pub fn text_input<'a, Msg: Clone + 'a, F>(
    placeholder: &str,
    value: &str,
    on_change: F,
) -> TextInput<'a, Msg>
where
    F: 'a + Fn(String) -> Msg,
{
    TextInput::new(placeholder, value)
        .on_input(on_change)
        .style(elements::text_input_style)
        .padding(8)
}
