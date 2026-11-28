//! The shape of a symbol: how big it is and where its pins are.
//!
//! Symbols are small and sized by their pins. Inputs are down the left
//! side and outputs down the right, one grid unit apart, in the order the
//! block or module declares them. A symbol with N pins on its busier side
//! is N + 1 units tall.
//!
//! How a symbol is drawn is not decided here, only where things are.

use std::collections::{BTreeMap, HashMap};

use crate::expr::Expr;
use crate::library;
use crate::model::{Dir, Instance, Module, Place, Project};

/// How wide every symbol is, in grid units.
pub const WIDTH: i32 = 4;

/// A pin, by where it is on an unturned symbol whose top left corner is
/// at the origin.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pin {
    pub name: String,
    pub dir: Dir,
    pub dx: i32,
    pub dy: i32,
    /// An input that may be left unconnected.
    pub optional: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Symbol {
    pub width: i32,
    pub height: i32,
    pub pins: Vec<Pin>,
}

impl Symbol {
    /// A symbol for pins given in declared order, each on the left or
    /// the right: for each its name, direction, whether it may be left
    /// unconnected, and whether it is on the left.
    fn from_pins<'a>(pins: impl Iterator<Item = (&'a str, Dir, bool, bool)>) -> Symbol {
        let (mut left, mut right) = (0, 0);
        let pins: Vec<Pin> = pins
            .map(|(name, dir, optional, on_left)| {
                let (side, dx) = if on_left {
                    (&mut left, 0)
                } else {
                    (&mut right, WIDTH)
                };
                *side += 1;
                Pin {
                    name: name.to_owned(),
                    dir,
                    dx,
                    dy: *side,
                    optional,
                }
            })
            .collect();
        Symbol {
            width: WIDTH,
            height: left.max(right) + 1,
            pins,
        }
    }
}

/// Where a point of a symbol is on the sheet, once the symbol is placed.
/// A symbol turns about its origin, clockwise, in quarter turns.
pub fn placed(place: &Place, dx: i32, dy: i32) -> (i32, i32) {
    let (dx, dy) = match place.rot {
        90 => (-dy, dx),
        180 => (-dx, -dy),
        270 => (dy, -dx),
        _ => (dx, dy),
    };
    (place.x + dx, place.y + dy)
}

/// Gives the symbol of whatever an instance is an instance of.
pub trait Symbols {
    /// The symbol of the block or module called `of`, if there is one,
    /// as it is with its parameters at their defaults.
    fn symbol(&self, of: &str) -> Option<Symbol>;

    /// The symbol of an instance: of what it is an instance of, with
    /// the pins that has for the parameters the instance gives. A gate
    /// has as many inputs as its instance says.
    fn symbol_of(&self, instance: &Instance) -> Option<Symbol> {
        match library::block(&instance.of) {
            Some(block) => Some(block_symbol(&block, &instance.params)),
            None => self.symbol(&instance.of),
        }
    }
}

/// The symbol of a block of the library with these parameters given.
fn block_symbol(block: &library::Block, given: &BTreeMap<String, Expr>) -> Symbol {
    let pins = block.pins_for(&block.numbers(given));
    Symbol::from_pins(
        pins.iter()
            .map(|pin| (pin.name, pin.dir, pin.optional, pin.dir == Dir::In)),
    )
}

/// The starter library alone.
pub struct LibrarySymbols;

impl Symbols for LibrarySymbols {
    fn symbol(&self, of: &str) -> Option<Symbol> {
        let block = library::block(of)?;
        Some(Symbol::from_pins(block.pins.iter().map(|pin| {
            (pin.name, pin.dir, pin.optional, pin.dir == Dir::In)
        })))
    }
}

/// The starter library and the modules of a project.
impl Symbols for Project {
    fn symbol(&self, of: &str) -> Option<Symbol> {
        LibrarySymbols.symbol(of).or_else(|| {
            let module = self.modules.get(of)?;
            Some(Symbol::from_pins(module.ports.iter().map(|port| {
                (
                    port.name.as_str(),
                    port.dir,
                    false,
                    port.side.is_left(port.dir),
                )
            })))
        })
    }
}

/// What an instance can be an instance of, as far as the editor needs
/// to know it: a block of the library or a module of the project.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Part {
    /// Parameters and their defaults, in declared order.
    pub params: Vec<(String, Expr)>,
    /// Pins in declared order: name, direction, width in terms of the
    /// parameters, and whether it may be left unconnected.
    pub pins: Vec<(String, Dir, Expr, bool)>,
    /// For each pin, whether it is on the left of the symbol.
    pub left: Vec<bool>,
}

impl Part {
    fn of_block(block: &library::Block) -> Part {
        Part::of_block_with(block, &BTreeMap::new())
    }

    /// A block as an instance that gives it these parameters has it.
    fn of_block_with(block: &library::Block, given: &BTreeMap<String, Expr>) -> Part {
        let pins = block.pins_for(&block.numbers(given));
        Part {
            params: block
                .params_for(&block.numbers(given))
                .iter()
                .map(|(name, value)| ((*name).to_owned(), Expr::Int(*value)))
                .collect(),
            pins: pins
                .iter()
                .map(|pin| {
                    (
                        pin.name.to_owned(),
                        pin.dir,
                        pin.width.clone(),
                        pin.optional,
                    )
                })
                .collect(),
            left: pins.iter().map(|pin| pin.dir == Dir::In).collect(),
        }
    }

    pub fn of_module(module: &Module) -> Part {
        Part {
            params: module
                .params
                .iter()
                .map(|param| (param.name.clone(), param.default.clone()))
                .collect(),
            pins: module
                .ports
                .iter()
                .map(|port| (port.name.clone(), port.dir, port.width.clone(), false))
                .collect(),
            left: module
                .ports
                .iter()
                .map(|port| port.side.is_left(port.dir))
                .collect(),
        }
    }

    pub fn symbol(&self) -> Symbol {
        Symbol::from_pins(
            self.pins
                .iter()
                .zip(&self.left)
                .map(|((name, dir, _, optional), left)| (name.as_str(), *dir, *optional, *left)),
        )
    }
}

/// The parts a module may be drawn from: the starter library, and the
/// other modules of its project as they were when this was made. A
/// module of the project with the name of a block is hidden by it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Parts {
    modules: BTreeMap<String, Part>,
    /// The modules that may not be placed, each with why.
    refused: BTreeMap<String, String>,
}

impl Parts {
    /// The starter library alone.
    pub fn library() -> Parts {
        Parts::default()
    }

    /// The library and these modules.
    pub fn with_modules<'a>(modules: impl Iterator<Item = &'a Module>) -> Parts {
        Parts {
            modules: modules
                .map(|module| (module.name.clone(), Part::of_module(module)))
                .collect(),
            refused: BTreeMap::new(),
        }
    }

    /// The same, with these modules not to be placed, each for the
    /// reason given: placing one would put a module inside itself. An
    /// instance of one that is already there is still drawn.
    pub fn refusing(mut self, refused: BTreeMap<String, String>) -> Parts {
        self.refused = refused;
        self
    }

    /// Adds a module, or takes the place of the one of its name.
    pub fn add(&mut self, module: &Module) {
        self.modules
            .insert(module.name.clone(), Part::of_module(module));
    }

    /// Why a module may not be placed, if it may not.
    pub fn refused(&self, of: &str) -> Option<&str> {
        self.refused.get(of).map(String::as_str)
    }

    pub fn part(&self, of: &str) -> Option<Part> {
        match library::block(of) {
            Some(block) => Some(Part::of_block(&block)),
            None => self.modules.get(of).cloned(),
        }
    }

    /// What an instance is an instance of, with the pins it has for the
    /// parameters the instance gives.
    pub fn part_of(&self, instance: &Instance) -> Option<Part> {
        match library::block(&instance.of) {
            Some(block) => Some(Part::of_block_with(&block, &instance.params)),
            None => self.modules.get(&instance.of).cloned(),
        }
    }

    /// The names of the modules that may be placed, in order.
    pub fn modules(&self) -> impl Iterator<Item = &str> {
        let allowed = self
            .modules
            .keys()
            .filter(|name| !self.refused.contains_key(*name));
        allowed.map(String::as_str)
    }
}

impl Symbols for Parts {
    fn symbol(&self, of: &str) -> Option<Symbol> {
        self.part(of).map(|part| part.symbol())
    }
}

/// A place on the sheet where something can be connected: a pin of an
/// instance, or a port of the module.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PinPoint<'a> {
    pub at: (i32, i32),
    /// The ID of the port or net it is connected to, if any. A port is
    /// its own signal.
    pub signal: Option<&'a str>,
    /// The instance and pin name; `None` for a port of the module.
    pub pin: Option<(&'a Instance, String)>,
    /// A name for messages, such as `count.D` or `port clk`.
    pub label: String,
}

/// Every pin and port of the module that has been placed.
pub fn pin_points<'a>(module: &'a Module, symbols: &dyn Symbols) -> Vec<PinPoint<'a>> {
    let places: HashMap<&str, &Place> = module
        .geometry
        .places
        .iter()
        .map(|place| (place.of.as_str(), place))
        .collect();
    let place_of = |id: &str| places.get(id).copied();
    let mut points = Vec::new();
    for port in &module.ports {
        if let Some(place) = place_of(&port.id) {
            points.push(PinPoint {
                at: (place.x, place.y),
                signal: Some(port.id.as_str()),
                pin: None,
                label: format!("port {}", port.name),
            });
        }
    }
    for instance in &module.instances {
        let (Some(place), Some(symbol)) = (place_of(&instance.id), symbols.symbol_of(instance))
        else {
            continue;
        };
        for pin in symbol.pins {
            points.push(PinPoint {
                at: placed(place, pin.dx, pin.dy),
                signal: instance.conn.get(&pin.name).map(String::as_str),
                label: format!("{}.{}", instance.name, pin.name),
                pin: Some((instance, pin.name)),
            });
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_are_sized_by_their_pins() {
        // Every block: N pins on the busier side, N + 1 units tall.
        for block in library::blocks() {
            let symbol = LibrarySymbols.symbol(block.name).unwrap();
            let inputs = block.pins.iter().filter(|pin| pin.dir == Dir::In).count() as i32;
            let outputs = block.pins.len() as i32 - inputs;
            assert_eq!(symbol.height, inputs.max(outputs) + 1, "{}", block.name);
            assert_eq!(symbol.width, WIDTH);
            // Pins are on the edges, inside the height, and no two share a spot.
            let mut spots: Vec<(i32, i32)> =
                symbol.pins.iter().map(|pin| (pin.dx, pin.dy)).collect();
            assert!(
                symbol
                    .pins
                    .iter()
                    .all(|pin| (1..symbol.height).contains(&pin.dy)),
                "{}",
                block.name
            );
            assert!(
                symbol
                    .pins
                    .iter()
                    .all(|pin| pin.dx == if pin.dir == Dir::In { 0 } else { WIDTH })
            );
            spots.sort_unstable();
            spots.dedup();
            assert_eq!(spots.len(), block.pins.len(), "{}", block.name);
        }
        let reg = LibrarySymbols.symbol("reg").unwrap();
        let at = |name: &str| {
            reg.pins
                .iter()
                .find(|pin| pin.name == name)
                .map(|pin| (pin.dx, pin.dy))
        };
        assert_eq!(
            (reg.height, at("CLK"), at("RST"), at("Q")),
            (5, Some((0, 1)), Some((0, 4)), Some((4, 1)))
        );
        assert_eq!(LibrarySymbols.symbol("nothing"), None);
    }

    #[test]
    fn a_symbol_turns_about_its_origin() {
        let place = |rot| Place {
            of: "u_x".into(),
            x: 10,
            y: 20,
            rot,
        };
        assert_eq!(placed(&place(0), 4, 1), (14, 21));
        assert_eq!(placed(&place(90), 4, 1), (9, 24));
        assert_eq!(placed(&place(180), 4, 1), (6, 19));
        assert_eq!(placed(&place(270), 4, 1), (11, 16));
    }
}
