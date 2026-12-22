//! Shared design-system primitives built on `theme::Palette` and `theme::TYPE_*`.
//!
//! Deepens the UI seam so Home, Settings, Studio, Search, and Browse pages all
//! share identical spacing rhythm, concentric radii, neutral 1px artwork
//! outlines (`better-ui`), soft card grouping (`better-layout`), and heading
//! hierarchy (`better-typography`).

#![allow(dead_code)]

use rust_glass::prelude::*;

use crate::theme::{self, Palette};

/// Consistent section heading with space-first rhythm (no noisy 1px lines).
pub fn section_header(ui: &mut Ui, pal: &Palette, title: &str, trailing: impl FnOnce(&mut Ui)) {
    ui.space(theme::SPACE_16);
    ui.horizontal(|ui| {
        ui.styled_text(
            title,
            TextStyle::new(theme::type_size(theme::TypeRole::SectionTitle))
                .weight(Weight::Semibold),
            pal.text_primary,
        );
        ui.horizontal_right(trailing);
    });
    ui.space(theme::SPACE_8);
}

/// Subtle uppercase overline used for sub-groups inside cards or lists.
pub fn overline(ui: &mut Ui, pal: &Palette, label: &str) {
    ui.styled_text(
        label,
        TextStyle::new(theme::type_size(theme::TypeRole::Overline)).weight(Weight::Semibold),
        pal.text_tertiary,
    );
}

/// Neutral 1px inset outline around artwork (`better-ui`: pure black/white at
/// 10% alpha so tinted neutrals never fringe album covers).
pub fn art_outline_color(pal: &Palette) -> Color {
    if pal.dark {
        Color::WHITE.alpha(0.10)
    } else {
        Color::BLACK.alpha(0.10)
    }
}

/// Paint a square artwork frame with a concentric corner radius, fallback icon,
/// and subtle 1px neutral edge. Returns the allocated `Rect`.
pub fn art_frame(
    ui: &mut Ui,
    pal: &Palette,
    art: Option<ImageId>,
    size: f32,
    radius: f32,
    icon_size: f32,
) -> Rect {
    let resp = ui.allocate_response(vec2(size, size), Sense::Hover);
    let r = resp.rect;
    let mut p = ui.painter();
    match art {
        Some(id) => {
            p.image(
                r,
                Corner::Radius(radius),
                id,
                rect(0.0, 0.0, 1.0, 1.0),
                Color::WHITE,
            );
        }
        None => {
            p.fill(r, Corner::Radius(radius), pal.surface_raised);
            p.icon(r.center(), icon_size, Icon::Music, pal.text_tertiary);
        }
    }
    p.stroke(r, Corner::Radius(radius), 1.0, art_outline_color(pal));
    r
}

/// Rounded, soft elevated card container for grouping related Settings rows.
/// Built on the framework `Ui::card`, which paints the card surface behind
/// the content (previous-frame height) — painting a fill after the widgets
/// would wash over them. Space separates cards; no hairline rules.
pub fn settings_card(
    ui: &mut Ui,
    pal: &Palette,
    title: &str,
    description: Option<&str>,
    f: impl FnOnce(&mut Ui),
) {
    ui.space(theme::SPACE_16);
    ui.card(|ui| {
        ui.styled_text(
            title,
            TextStyle::new(theme::type_size(theme::TypeRole::CardTitle)).weight(Weight::Semibold),
            pal.text_primary,
        );
        if let Some(desc) = description {
            ui.space(2.0);
            ui.styled_text(
                desc,
                TextStyle::new(theme::type_size(theme::TypeRole::CardSubtitle)),
                pal.text_secondary,
            );
        }
        ui.space(theme::SPACE_8);
        f(ui);
    });
}

/// Unified pill chip used for Settings tabs, filters, and quick presets.
/// Active state is the button's own accent tint (painted by the widget,
/// under its label), not a fill drawn over it afterwards.
pub fn pill_chip(ui: &mut Ui, pal: &Palette, label: &str, active: bool) -> Response {
    let mut button = Button::new(label).small();
    if active {
        button = button.tinted(pal.accent);
    }
    ui.add(button)
}
