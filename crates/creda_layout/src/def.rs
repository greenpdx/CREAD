//! DEF, as much as naming what is under the mouse needs: its units, the
//! die, the components placed, and the pins.

use crate::gds::Transform;

/// A component placed, as DEF has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub name: String,
    pub cell: String,
    /// Where the lower left of its box lands, in DEF units.
    pub at: (i32, i32),
    pub orient: String,
}

/// A pin's shape, placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub name: String,
    pub net: String,
    pub direction: String,
    pub layer: String,
    /// Its box, in DEF units.
    pub area: [i32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Def {
    pub design: String,
    /// DEF units to a micron.
    pub per_micron: f64,
    pub die: Option<[i32; 4]>,
    pub components: Vec<Component>,
    pub pins: Vec<Pin>,
}

/// The transform an orientation gives, before it is moved into place:
/// N as it is, S turned half round, W and E a quarter anticlockwise and
/// clockwise; F mirrored in the y axis after.
pub fn orientation(orient: &str) -> Option<Transform> {
    let (a, b, c, d) = match orient {
        "N" => (1.0, 0.0, 0.0, 1.0),
        "S" => (-1.0, 0.0, 0.0, -1.0),
        "W" => (0.0, -1.0, 1.0, 0.0),
        "E" => (0.0, 1.0, -1.0, 0.0),
        "FN" => (-1.0, 0.0, 0.0, 1.0),
        "FS" => (1.0, 0.0, 0.0, -1.0),
        "FW" => (0.0, 1.0, 1.0, 0.0),
        "FE" => (0.0, -1.0, -1.0, 0.0),
        _ => return None,
    };
    Some(Transform {
        a,
        b,
        c,
        d,
        e: 0.0,
        f: 0.0,
    })
}

/// Where a cell whose own box is `cell_box` ends up, placed at `at` as
/// `orient` says: turned, then moved so its box's lower left is at `at`.
pub fn placed(cell_box: [i32; 4], at: (i32, i32), orient: &str) -> Option<(Transform, [i32; 4])> {
    let turn = orientation(orient)?;
    let corners = [(cell_box[0], cell_box[1]), (cell_box[2], cell_box[3])]
        .map(|(x, y)| turn.apply((f64::from(x), f64::from(y))));
    let low = (
        corners[0].0.min(corners[1].0),
        corners[0].1.min(corners[1].1),
    );
    let high = (
        corners[0].0.max(corners[1].0),
        corners[0].1.max(corners[1].1),
    );
    let shift = (f64::from(at.0) - low.0, f64::from(at.1) - low.1);
    let transform = Transform {
        e: shift.0,
        f: shift.1,
        ..turn
    };
    let area = [
        at.0,
        at.1,
        (high.0 + shift.0).round() as i32,
        (high.1 + shift.1).round() as i32,
    ];
    Some((transform, area))
}

fn number(token: Option<&str>) -> Result<i32, String> {
    let token = token.ok_or("the DEF ends in a number")?;
    token
        .parse::<f64>()
        .map(|value| value.round() as i32)
        .map_err(|_| format!("`{token}` is not a number"))
}

/// A point, `( x y )`.
fn point<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Result<(i32, i32), String> {
    if tokens.next() != Some("(") {
        return Err("a point is ( x y )".to_owned());
    }
    let x = number(tokens.next())?;
    let y = number(tokens.next())?;
    if tokens.next() != Some(")") {
        return Err("a point is ( x y )".to_owned());
    }
    Ok((x, y))
}

impl Def {
    pub fn read(text: &str) -> Result<Self, String> {
        let mut def = Self {
            per_micron: 1000.0,
            ..Self::default()
        };
        // Statements end with `;`; comments start with `#`.
        let bare: String = text
            .lines()
            .map(|line| line.split('#').next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        let statements: Vec<Vec<&str>> = bare
            .split(';')
            .map(|statement| statement.split_whitespace().collect())
            .collect();
        let mut section = "";
        for statement in &statements {
            // A section ends with `END name`, with no `;` of its own: it
            // leads the statement after its last entry.
            let mut words = &statement[..];
            if words.first() == Some(&"END") && words.len() >= 2 {
                if words[1] == section {
                    section = "";
                }
                words = &words[2..];
            }
            let Some(&first) = words.first() else {
                continue;
            };
            if section.is_empty() {
                match first {
                    "DESIGN" => def.design = words.get(1).copied().unwrap_or_default().to_owned(),
                    "UNITS" => {
                        def.per_micron = words
                            .get(3)
                            .and_then(|value| value.parse().ok())
                            .ok_or("UNITS DISTANCE MICRONS n")?;
                    }
                    "DIEAREA" => {
                        let mut tokens = words[1..].iter().copied();
                        let (low, high) = (point(&mut tokens)?, point(&mut tokens)?);
                        def.die = Some([
                            low.0.min(high.0),
                            low.1.min(high.1),
                            low.0.max(high.0),
                            low.1.max(high.1),
                        ]);
                    }
                    "COMPONENTS" => section = "COMPONENTS",
                    "PINS" => section = "PINS",
                    _ => {}
                }
                continue;
            }
            let mut tokens = words.iter().copied().peekable();
            if tokens.next() != Some("-") {
                continue;
            }
            match section {
                "COMPONENTS" => {
                    let name = tokens.next().ok_or("a component with no name")?.to_owned();
                    let cell = tokens.next().ok_or("a component with no cell")?.to_owned();
                    while let Some(token) = tokens.next() {
                        if matches!(token, "PLACED" | "FIXED" | "COVER") {
                            let at = point(&mut tokens)?;
                            let orient = tokens
                                .next()
                                .ok_or("a placement with no orientation")?
                                .to_owned();
                            def.components.push(Component {
                                name: name.clone(),
                                cell: cell.clone(),
                                at,
                                orient,
                            });
                            break;
                        }
                    }
                }
                _ => {
                    let name = tokens.next().ok_or("a pin with no name")?.to_owned();
                    let (mut net, mut direction) = (String::new(), String::new());
                    let mut shapes: Vec<(String, [i32; 4])> = Vec::new();
                    let mut placed_at = None;
                    let finish = |shapes: &mut Vec<(String, [i32; 4])>,
                                  at: Option<((i32, i32), String)>,
                                  pins: &mut Vec<Pin>,
                                  net: &str,
                                  direction: &str| {
                        let Some((at, orient)) = at else { return };
                        let Some(turn) = orientation(&orient) else {
                            return;
                        };
                        for (layer, area) in shapes.drain(..) {
                            let a = turn.apply((f64::from(area[0]), f64::from(area[1])));
                            let b = turn.apply((f64::from(area[2]), f64::from(area[3])));
                            pins.push(Pin {
                                name: name.clone(),
                                net: net.to_owned(),
                                direction: direction.to_owned(),
                                layer,
                                area: [
                                    (a.0.min(b.0)) as i32 + at.0,
                                    (a.1.min(b.1)) as i32 + at.1,
                                    (a.0.max(b.0)) as i32 + at.0,
                                    (a.1.max(b.1)) as i32 + at.1,
                                ],
                            });
                        }
                    };
                    while let Some(token) = tokens.next() {
                        match token {
                            "NET" => net = tokens.next().unwrap_or_default().to_owned(),
                            "DIRECTION" => direction = tokens.next().unwrap_or_default().to_owned(),
                            "PORT" => {
                                finish(
                                    &mut shapes,
                                    placed_at.take(),
                                    &mut def.pins,
                                    &net,
                                    &direction,
                                );
                            }
                            "LAYER" => {
                                let layer = tokens.next().unwrap_or_default().to_owned();
                                if tokens.peek() == Some(&"MASK") {
                                    tokens.next();
                                    tokens.next();
                                }
                                if tokens.peek() == Some(&"SPACING")
                                    || tokens.peek() == Some(&"DESIGNRULEWIDTH")
                                {
                                    tokens.next();
                                    tokens.next();
                                }
                                let (low, high) = (point(&mut tokens)?, point(&mut tokens)?);
                                shapes.push((layer, [low.0, low.1, high.0, high.1]));
                            }
                            "PLACED" | "FIXED" | "COVER" => {
                                let at = point(&mut tokens)?;
                                let orient = tokens.next().unwrap_or("N").to_owned();
                                placed_at = Some((at, orient));
                            }
                            _ => {}
                        }
                    }
                    finish(
                        &mut shapes,
                        placed_at.take(),
                        &mut def.pins,
                        &net,
                        &direction,
                    );
                }
            }
        }
        Ok(def)
    }
}
