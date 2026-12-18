use rust_glass::prelude::*;

/// Phase 0 Spike A: does rust-glass 0.4.0 build/run on Windows, and can its
/// immediate-mode widgets carry the oopylo shell (sidebar, search field,
/// long scrolling list, player bar)?
struct SpikeA {
    query: String,
    folder: usize,
    volume: f32,
    playing: bool,
    rows: Vec<String>,
}

impl SpikeA {
    fn new() -> Self {
        Self {
            query: String::new(),
            folder: 0,
            volume: 0.4,
            playing: false,
            rows: (1..=10_000)
                .map(|i| format!("Track {i} — Spike Artist"))
                .collect(),
        }
    }
}

impl App for SpikeA {
    fn setup(&mut self, ctx: &mut Context) {
        ctx.theme.dark = true;
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        ctx.background().gradient(
            screen.expand(64.0),
            0.0,
            Color::INDIGO,
            Color::ORANGE,
            vec2(0.5, 0.5),
        );

        let side = rect(14.0, 14.0, 220.0, screen.height() - 14.0 - 92.0);
        let main = Rect {
            min: vec2(side.max.x + 14.0, 0.0),
            max: vec2(screen.max.x, screen.max.y - 78.0),
        };

        region(ctx, "page", main.shrink2(vec2(20.0, 8.0)), |ui| {
            ui.heading("oopylo — Spike A");
            ui.search_field(&mut self.query, "Search tracks, albums, artists");
            ScrollArea::new()
                .id("rows")
                .show_rows(ui, 28.0, self.rows.len(), |ui, range| {
                    for i in range {
                        ui.label(&self.rows[i]);
                    }
                });
        });

        Panel::new("side", side).show(ctx, |ui| {
            nav_list(
                ui,
                &mut self.folder,
                &[(Icon::Search, "Search"), (Icon::Calendar, "Library")],
            );
        });

        let player = rect(14.0, screen.max.y - 78.0, screen.max.x - 28.0, 64.0);
        Panel::new("player", player).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let label = if self.playing { "Pause" } else { "Play" };
                if ui.prominent_button(label).clicked() {
                    self.playing = !self.playing;
                }
                ui.slider(&mut self.volume, 0.0..=1.0);
                ui.label(if self.query.is_empty() {
                    "Nothing searched yet"
                } else {
                    &self.query
                });
            });
        });
    }
}

fn main() -> Result<(), String> {
    let options = Options {
        title: "oopylo — Spike A".into(),
        size: (960.0, 640.0),
        ..Default::default()
    };
    run(options, SpikeA::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::headless::Headless;

    #[test]
    fn headless_renders_shell() {
        let mut app = SpikeA::new();
        let mut h = Headless::new(1280, 800, 1.0).expect("headless GPU context");
        app.setup(&mut h.ctx);
        h.settle(&mut app, 1.0);
        let pixels = h.pixels();
        assert_eq!(pixels.len(), 1280 * 800 * 4);
        assert!(pixels.iter().any(|&b| b != 0), "frame is entirely black");
    }
}
