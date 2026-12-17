//! Styled terminal widgets of the CLI: text, input, confirm and select.

use crate::prelude::*;

use rigging::{
    render::Block,
    style::BorderStyle,
    widgets::{ConfirmPrompt, Input, SelectMenu, Text},
};

pub const MIN_WIDTH: usize = 80;
pub const INPUT_MAX_HEIGHT: usize = 20;

/// Creates stylized Text widget.
pub fn text_widget(content: impl Into<String>) -> Block<Text> {
    let cfg = Config::get();
    let brand_color = cfg.theme.brand_color();
    let bg_color = cfg.theme.bg_color();

    Text::new(content)
        .markdown(true)
        .min_width(MIN_WIDTH)
        .border_style(BorderStyle::Rounded)
        .border_color(brand_color)
        .accent_color(brand_color)
        .background_color(bg_color)
        .padding_hor(1)
        .margin_bottom(1)
}

/// Creates stylized Input widget.
pub fn input_widget() -> Block<Input> {
    let cfg = Config::get();
    let brand_color = cfg.theme.brand_color();
    let bg_color = cfg.theme.bg_color();

    Input::new()
        .min_width(MIN_WIDTH)
        .border_style(BorderStyle::Rounded)
        .border_color(brand_color)
        .background_color(bg_color)
        .padding_hor(1)
        .show_cursor(true)
        .clear_after(true)
}

/// Creates stylized ConfirmPrompt widget.
pub fn confirm_widget(prompt: impl AsRef<str>) -> Block<ConfirmPrompt> {
    let cfg = Config::get();
    let brand_color = cfg.theme.brand_color();
    let bg_color = cfg.theme.bg_color();

    ConfirmPrompt::new(prompt.as_ref())
        .markdown(true)
        .min_width(MIN_WIDTH)
        .border_style(BorderStyle::Rounded)
        .border_color(brand_color)
        .accent_color(brand_color)
        .background_color(bg_color)
        .padding_hor(1)
        .margin_bottom(1)
        .clear_after(true)
}

/// Creates stylized SelectMenu widget.
pub fn select_widget(prompt: impl Into<String>, items: Vec<String>) -> Block<SelectMenu> {
    let cfg = Config::get();
    let brand_color = cfg.theme.brand_color();
    let bg_color = cfg.theme.bg_color();

    SelectMenu::new(prompt, items)
        .markdown(true)
        .min_width(MIN_WIDTH)
        .border_style(BorderStyle::Rounded)
        .border_color(brand_color)
        .accent_color(brand_color)
        .background_color(bg_color)
        .padding_hor(1)
        .margin_bottom(1)
        .clear_after(true)
}
