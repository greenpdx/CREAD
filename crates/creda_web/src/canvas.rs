//! Painting a display list on a canvas.
//!
//! This is the only place that knows both what a display list is and
//! what a canvas is, and it is a loop. How each style looks is the table
//! in [`paint`].

use creda_schem::draw::{Align, Item, Style};
use wasm_bindgen::JsValue;
use web_sys::CanvasRenderingContext2d;

/// What is behind everything.
pub const BACKGROUND: &str = "#101418";

/// How a style looks: its color, how thick its lines are in pixels, and
/// whether they are dashed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Paint {
    pub color: &'static str,
    pub width: f64,
    pub dashed: bool,
    /// For a rectangle, what it is filled with.
    pub fill: Option<&'static str>,
}

pub fn paint(style: Style) -> Paint {
    let line = |color, width| Paint {
        color,
        width,
        dashed: false,
        fill: None,
    };
    match style {
        Style::Grid => line("#2d3945", 1.0),
        Style::Body => Paint {
            fill: Some("#18212b"),
            ..line("#6e7f91", 1.0)
        },
        Style::Name | Style::Value => line("#e6edf3", 1.0),
        Style::Kind | Style::PinName => line("#8b949e", 1.0),
        Style::Pin => line("#6e7f91", 1.0),
        Style::PinOpen => line("#d29922", 1.0),
        Style::Wire => line("#3fb950", 1.0),
        Style::Bus => line("#58a6ff", 3.0),
        Style::Unrouted => Paint {
            dashed: true,
            ..line("#8b949e", 1.0)
        },
        Style::Junction => line("#e6edf3", 1.0),
        Style::Bubble => line("#e6edf3", 1.0),
        Style::Dangling => line("#f85149", 1.0),
        Style::Control => Paint {
            fill: Some("#1c2330"),
            ..line("#d2a8ff", 1.0)
        },
        Style::Lit => line("#ffd33d", 1.0),
        Style::Dark => line("#4a525c", 1.0),
        Style::Port | Style::PortName => line("#d2a8ff", 1.0),
        Style::Selected => line("#f0b72f", 2.0),
        Style::Preview => Paint {
            dashed: true,
            ..line("#e6edf3", 1.0)
        },
        Style::Error => line("#f85149", 2.0),
        // A state machine: states filled as bodies are, transitions in
        // the grey of a name.
        Style::State => Paint {
            fill: Some("#18212b"),
            ..line("#8b949e", 1.5)
        },
        Style::Transition => line("#8b949e", 1.5),
        Style::Current => Paint {
            fill: Some("#1f3a25"),
            ..line("#56d364", 3.0)
        },
        Style::Unvisited => Paint {
            dashed: true,
            fill: Some("#101418"),
            ..line("#6e7f91", 1.0)
        },
        Style::Hover => line("#f0b72f", 1.0),
        // While simulating: bright for 1, dim for 0, red for unknown,
        // blue for driven by nothing.
        Style::One => line("#56d364", 2.0),
        Style::Zero => line("#1f6f37", 1.0),
        Style::Unknown => line("#f85149", 1.0),
        Style::Floating => line("#79c0ff", 1.0),
        Style::Live => line("#f0e68c", 1.0),
        Style::Probe => line("#f0e68c", 2.0),
        Style::WaveAxis => line("#6e7f91", 1.0),
        Style::WaveName | Style::WaveText => line("#e6edf3", 1.0),
        Style::WaveBus => line("#58a6ff", 1.0),
        Style::WaveBusy => Paint {
            fill: Some("#2f5d8a"),
            ..line("#2f5d8a", 1.0)
        },
        Style::WaveUnknown => Paint {
            fill: Some("#5c2326"),
            ..line("#f85149", 1.0)
        },
        Style::WaveCursor => line("#f0b72f", 1.0),
        Style::WaveMarker => Paint {
            dashed: true,
            ..line("#f0b72f", 1.0)
        },
    }
}

/// Where to put a line of this width so that it covers whole pixels and
/// is not blurred across two.
fn crisp(at: f64, width: f64) -> f64 {
    if width.round() % 2.0 == 1.0 {
        at.floor() + 0.5
    } else {
        at.round()
    }
}

/// Paints a display list. `width` and `height` are the size the list was
/// made for, and `pixel_ratio` is how many canvas pixels each of its
/// pixels is, 1 on an ordinary screen.
pub fn draw(
    context: &CanvasRenderingContext2d,
    items: &[Item],
    (width, height): (f64, f64),
    pixel_ratio: f64,
) -> Result<(), JsValue> {
    context.set_transform(pixel_ratio, 0.0, 0.0, pixel_ratio, 0.0, 0.0)?;
    context.set_fill_style_str(BACKGROUND);
    context.fill_rect(0.0, 0.0, width, height);
    context.set_text_baseline("middle");
    let solid = js_sys::Array::new();
    let dashes = js_sys::Array::of2(&JsValue::from_f64(4.0), &JsValue::from_f64(4.0));

    for item in items {
        match item {
            Item::Grid { at, step } => {
                context.set_fill_style_str(paint(Style::Grid).color);
                let mut x = at.0;
                while x < width {
                    let mut y = at.1;
                    while y < height {
                        context.fill_rect(x.floor(), y.floor(), 1.0, 1.0);
                        y += step;
                    }
                    x += step;
                }
            }
            Item::Line { from, to, style } => {
                let paint = paint(*style);
                context.set_stroke_style_str(paint.color);
                context.set_line_width(paint.width);
                context.set_line_dash(if paint.dashed { &dashes } else { &solid })?;
                context.begin_path();
                // Lines along the grid are put on whole pixels; a line
                // at an angle is left where it is.
                let straight = from.0 == to.0 || from.1 == to.1;
                let place = |at: f64| if straight { crisp(at, paint.width) } else { at };
                context.move_to(place(from.0), place(from.1));
                context.line_to(place(to.0), place(to.1));
                context.stroke();
            }
            Item::Rect {
                x,
                y,
                width,
                height,
                style,
            } => {
                let paint = paint(*style);
                let (x0, y0) = (crisp(*x, paint.width), crisp(*y, paint.width));
                let (x1, y1) = (
                    crisp(x + width, paint.width),
                    crisp(y + height, paint.width),
                );
                if let Some(fill) = paint.fill {
                    context.set_fill_style_str(fill);
                    context.fill_rect(x0, y0, x1 - x0, y1 - y0);
                }
                context.set_stroke_style_str(paint.color);
                context.set_line_width(paint.width);
                context.set_line_dash(&solid)?;
                context.stroke_rect(x0, y0, x1 - x0, y1 - y0);
            }
            Item::Text {
                at,
                text,
                size,
                align,
                style,
            } => {
                context.set_fill_style_str(paint(*style).color);
                context.set_font(&format!("{size:.1}px system-ui, sans-serif"));
                context.set_text_align(match align {
                    Align::Start => "left",
                    Align::Center => "center",
                    Align::End => "right",
                });
                context.fill_text(text, at.0, at.1)?;
            }
            // A ring, filled first if its style is, and dashed if that
            // is how its style draws lines.
            Item::Circle { at, radius, style } => {
                let paint = paint(*style);
                context.begin_path();
                context.arc(at.0, at.1, *radius, 0.0, std::f64::consts::TAU)?;
                if let Some(fill) = paint.fill {
                    context.set_fill_style_str(fill);
                    context.fill();
                }
                context.set_stroke_style_str(paint.color);
                context.set_line_width(paint.width);
                context.set_line_dash(if paint.dashed { &dashes } else { &solid })?;
                context.stroke();
            }
            Item::Marker { at, radius, style } => {
                context.set_fill_style_str(paint(*style).color);
                context.begin_path();
                context.arc(
                    at.0.floor() + 0.5,
                    at.1.floor() + 0.5,
                    *radius,
                    0.0,
                    std::f64::consts::TAU,
                )?;
                context.fill();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_has_a_color() {
        for style in Style::ALL {
            let paint = paint(style);
            assert!(
                paint.color.starts_with('#') && paint.color.len() == 7,
                "{style:?}"
            );
            assert!(paint.width >= 1.0);
            assert_ne!(paint.color, BACKGROUND, "{style:?} would not be seen");
        }
    }

    #[test]
    fn lines_cover_whole_pixels() {
        // One pixel wide: centered on a pixel. Two: on the line between.
        assert_eq!(
            (crisp(10.2, 1.0), crisp(10.9, 1.0), crisp(10.0, 3.0)),
            (10.5, 10.5, 10.5)
        );
        assert_eq!((crisp(10.2, 2.0), crisp(10.9, 2.0)), (10.0, 11.0));
    }
}
