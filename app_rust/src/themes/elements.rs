use crate::themes::*;
use iced::overlay::menu;
use iced::widget::{button, checkbox, container, pick_list, progress_bar, radio, text_input};
use iced::{Border, Color, Shadow, Theme, Vector};

fn background() -> Color {
    match get_theme() {
        Style::Light => WHITE,
        Style::Dark => DARK_BG,
    }
}

fn foreground() -> Color {
    match get_theme() {
        Style::Light => DARK_BG,
        Style::Dark => WHITE,
    }
}

pub fn button_style(color: Color, is_outlined: bool, status: button::Status) -> button::Style {
    let active = button::Style {
        background: Some(if is_outlined { background() } else { color }.into()),
        text_color: if is_outlined { color } else { WHITE },
        border: Border {
            color: if is_outlined { color } else { WHITE },
            width: if is_outlined {
                BUTTON_BORDER_WIDTH
            } else {
                0.0
            },
            radius: BUTTON_RADIUS.into(),
        },
        ..Default::default()
    };
    match status {
        button::Status::Active | button::Status::Pressed => active,
        button::Status::Hovered => button::Style {
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.5),
                offset: Vector::new(0.0, 1.0),
                blur_radius: 0.0,
            },
            ..active
        },
        button::Status::Disabled => button::Style {
            background: Some(if is_outlined { background() } else { GREY }.into()),
            text_color: if is_outlined { GREY } else { WHITE },
            border: Border {
                color: if is_outlined { GREY } else { WHITE },
                ..active.border
            },
            ..active
        },
    }
}

pub fn button_table_style(color: Color, selected: bool, status: button::Status) -> button::Style {
    let (background, text_color) = match status {
        button::Status::Active | button::Status::Pressed => {
            (if selected { GREY } else { background() }, color)
        }
        button::Status::Hovered => (if selected { GREY } else { background() }, foreground()),
        button::Status::Disabled => (background(), GREY),
    };
    button::Style {
        background: Some(background.into()),
        text_color,
        ..Default::default()
    }
}

pub fn pick_list_style(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    match status {
        pick_list::Status::Hovered => pick_list::Style {
            text_color: WHITE,
            placeholder_color: WHITE,
            handle_color: WHITE,
            background: GREY.into(),
            border: Border {
                color: WHITE,
                width: 1.0,
                radius: BUTTON_RADIUS.into(),
            },
        },
        _ => pick_list::Style {
            text_color: foreground(),
            placeholder_color: GREY,
            handle_color: foreground(),
            background: background().into(),
            border: Border {
                color: foreground(),
                width: 1.0,
                radius: BUTTON_RADIUS.into(),
            },
        },
    }
}

pub fn menu_style(_theme: &Theme) -> menu::Style {
    menu::Style {
        background: background().into(),
        border: Border {
            color: foreground(),
            width: 1.0,
            radius: 0.0.into(),
        },
        text_color: foreground(),
        selected_text_color: foreground(),
        selected_background: GREY.into(),
        shadow: Shadow::default(),
    }
}

pub fn container_style(_theme: &Theme) -> container::Style {
    container::Style {
        text_color: Some(foreground()),
        background: Some(background().into()),
        ..Default::default()
    }
}

pub fn radio_style(color: Color, status: radio::Status) -> radio::Style {
    let active = radio::Style {
        background: background().into(),
        dot_color: color,
        border_width: 1.0,
        border_color: foreground(),
        text_color: None,
    };
    match status {
        radio::Status::Active { .. } => active,
        radio::Status::Hovered { .. } => radio::Style {
            dot_color: match get_theme() {
                Style::Light => color,
                Style::Dark => WHITE,
            },
            border_color: WHITE,
            ..active
        },
    }
}

pub fn progress_bar_style(color: Color) -> progress_bar::Style {
    progress_bar::Style {
        background: GREY.into(),
        bar: color.into(),
        border: Border {
            radius: BUTTON_RADIUS.into(),
            ..Default::default()
        },
    }
}

pub fn text_input_style(_theme: &Theme, _status: text_input::Status) -> text_input::Style {
    let (border_color, value) = match get_theme() {
        Style::Light => (GREY, Color::BLACK),
        Style::Dark => (WHITE, WHITE),
    };
    text_input::Style {
        background: background().into(),
        border: Border {
            color: border_color,
            width: BUTTON_BORDER_WIDTH,
            radius: BUTTON_RADIUS.into(),
        },
        icon: foreground(),
        placeholder: border_color,
        value,
        selection: border_color,
    }
}

pub fn checkbox_style(_theme: &Theme, _status: checkbox::Status) -> checkbox::Style {
    checkbox::Style {
        background: background().into(),
        icon_color: foreground(),
        border: Border {
            color: foreground(),
            width: BUTTON_BORDER_WIDTH,
            radius: BUTTON_RADIUS.into(),
        },
        text_color: None,
    }
}
