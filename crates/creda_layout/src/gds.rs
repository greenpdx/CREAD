//! GDSII read, and flattened: every shape of the top cell and the cells
//! under it, placed where it ends up, by layer and datatype.
//!
//! The stream is records: a length (two bytes, big-endian, the header
//! counted), a record type, a data type, and the data. Reals are eight
//! bytes in IBM's base-16 form.

use std::collections::{BTreeMap, HashMap, HashSet};

/// A layer and datatype, as GDS numbers them.
pub type Spec = (u16, u16);

/// A cell's element, as read.
#[derive(Clone, Debug)]
pub(crate) enum Element {
    /// A polygon: a boundary, or a box (drawn the same).
    Polygon { spec: Spec, points: Vec<(i32, i32)> },
    Path {
        spec: Spec,
        width: i32,
        kind: i16,
        begin: i32,
        end: i32,
        points: Vec<(i32, i32)>,
    },
    Text {
        spec: Spec,
        text: String,
        at: (i32, i32),
    },
    Cell {
        name: String,
        place: Place,
        array: Option<Array>,
    },
}

/// How a cell, or a text, is placed: mirrored in x first, then scaled,
/// then turned (degrees, anticlockwise), then moved.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Place {
    pub(crate) mirror: bool,
    pub(crate) scale: Option<f64>,
    pub(crate) angle: f64,
    pub(crate) at: (i32, i32),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Array {
    pub(crate) columns: i32,
    pub(crate) rows: i32,
    pub(crate) column_end: (i32, i32),
    pub(crate) row_end: (i32, i32),
}

/// An affine map, `(x, y)` to `(a x + b y + e, c x + d y + f)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub(crate) fn of(place: &Place, at: (f64, f64)) -> Self {
        let scale = place.scale.unwrap_or(1.0);
        let (sin, cos) = place.angle.to_radians().sin_cos();
        // Whole quarter turns kept exact.
        let exact = |value: f64| {
            if (value - value.round()).abs() < 1e-12 {
                value.round()
            } else {
                value
            }
        };
        let (sin, cos) = (exact(sin), exact(cos));
        let flip = if place.mirror { -1.0 } else { 1.0 };
        Self {
            a: scale * cos,
            b: -scale * sin * flip,
            c: scale * sin,
            d: scale * cos * flip,
            e: at.0,
            f: at.1,
        }
    }

    /// This after `inner`: `inner` first.
    pub fn then(&self, inner: &Self) -> Self {
        Self {
            a: self.a * inner.a + self.b * inner.c,
            b: self.a * inner.b + self.b * inner.d,
            c: self.c * inner.a + self.d * inner.c,
            d: self.c * inner.b + self.d * inner.d,
            e: self.a * inner.e + self.b * inner.f + self.e,
            f: self.c * inner.e + self.d * inner.f + self.f,
        }
    }

    /// What undoes it; the identity if nothing can (a scale of nought).
    pub fn inverse(&self) -> Self {
        let det = self.a * self.d - self.b * self.c;
        if det == 0.0 {
            return Self::IDENTITY;
        }
        let (a, b, c, d) = (self.d / det, -self.b / det, -self.c / det, self.a / det);
        Self {
            a,
            b,
            c,
            d,
            e: -(a * self.e + b * self.f),
            f: -(c * self.e + d * self.f),
        }
    }

    pub fn apply(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            self.a * x + self.b * y + self.e,
            self.c * x + self.d * y + self.f,
        )
    }

    pub(crate) fn point(&self, (x, y): (i32, i32)) -> (i32, i32) {
        let (x, y) = self.apply((f64::from(x), f64::from(y)));
        (x.round() as i32, y.round() as i32)
    }
}

/// A GDS library as read: its cells, and its unit.
#[derive(Debug, Default)]
pub struct Library {
    pub name: String,
    /// A database unit, in metres (1e-9 for sky130: a nanometre).
    pub unit: f64,
    pub(crate) cells: BTreeMap<String, Vec<Element>>,
}

/// A shape placed in the top cell.
#[derive(Clone, Debug, Default)]
pub struct Shapes {
    /// The polygons' points, one after another.
    pub points: Vec<(i32, i32)>,
    /// Where each polygon starts in `points`, and one past the last.
    pub starts: Vec<u32>,
}

impl Shapes {
    pub fn len(&self) -> usize {
        self.starts.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn polygon(&self, at: usize) -> &[(i32, i32)] {
        &self.points[self.starts[at] as usize..self.starts[at + 1] as usize]
    }

    /// A polygon added, turned anticlockwise if it was not, so that
    /// polygons overlapping fill as one under the non-zero rule.
    pub(crate) fn push(&mut self, mut points: Vec<(i32, i32)>) {
        if points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if points.len() < 3 {
            return;
        }
        if twice_area(&points) < 0 {
            points.reverse();
        }
        if self.starts.is_empty() {
            self.starts.push(0);
        }
        self.points.extend(points);
        self.starts.push(self.points.len() as u32);
    }
}

/// Twice a polygon's area, signed: positive anticlockwise.
pub fn twice_area(points: &[(i32, i32)]) -> i64 {
    let mut sum = 0i64;
    for (at, &(x0, y0)) in points.iter().enumerate() {
        let (x1, y1) = points[(at + 1) % points.len()];
        sum += i64::from(x0) * i64::from(y1) - i64::from(x1) * i64::from(y0);
    }
    sum
}

/// A text placed in the top cell.
#[derive(Clone, Debug)]
pub struct Text {
    pub spec: Spec,
    pub text: String,
    pub at: (i32, i32),
}

/// A cell placed in the top cell, as the top cell places it.
#[derive(Clone, Debug)]
pub struct Instance {
    pub cell: String,
    pub transform: Transform,
}

/// The top cell flattened.
#[derive(Debug, Default)]
pub struct Flat {
    pub top: String,
    pub shapes: BTreeMap<Spec, Shapes>,
    pub texts: Vec<Text>,
    /// The cells the top cell places itself, not those under them.
    pub instances: Vec<Instance>,
}

const HEADER: u8 = 0x00;
const BGNLIB: u8 = 0x01;
const LIBNAME: u8 = 0x02;
const UNITS: u8 = 0x03;
const ENDLIB: u8 = 0x04;
const BGNSTR: u8 = 0x05;
const STRNAME: u8 = 0x06;
const ENDSTR: u8 = 0x07;
const BOUNDARY: u8 = 0x08;
const PATH: u8 = 0x09;
const SREF: u8 = 0x0A;
const AREF: u8 = 0x0B;
const TEXT: u8 = 0x0C;
const LAYER: u8 = 0x0D;
const DATATYPE: u8 = 0x0E;
const WIDTH: u8 = 0x0F;
const XY: u8 = 0x10;
const ENDEL: u8 = 0x11;
const SNAME: u8 = 0x12;
const COLROW: u8 = 0x13;
const NODE: u8 = 0x15;
const TEXTTYPE: u8 = 0x16;
const STRING: u8 = 0x19;
const STRANS: u8 = 0x1A;
const MAG: u8 = 0x1B;
const ANGLE: u8 = 0x1C;
const PATHTYPE: u8 = 0x21;
const BOX: u8 = 0x2D;
const BOXTYPE: u8 = 0x2E;
const BGNEXTN: u8 = 0x30;
const ENDEXTN: u8 = 0x31;

/// An eight-byte GDS real: sign, a base-16 exponent less 64, and 56 bits
/// of fraction.
pub fn real(bytes: &[u8]) -> f64 {
    let exponent = i32::from(bytes[0] & 0x7f) - 64;
    let fraction = bytes[1..8]
        .iter()
        .fold(0u64, |sum, &byte| (sum << 8) | u64::from(byte));
    let value = fraction as f64 / 2f64.powi(56) * 16f64.powi(exponent);
    if bytes[0] & 0x80 != 0 { -value } else { value }
}

/// The element being read, its parts as they come.
#[derive(Default)]
struct Reading {
    kind: u8,
    layer: u16,
    datatype: u16,
    width: i32,
    path_kind: i16,
    begin: i32,
    end: i32,
    points: Vec<(i32, i32)>,
    name: String,
    text: String,
    place: Place,
    array: Option<(i32, i32)>,
}

impl Reading {
    fn finish(self) -> Result<Option<Element>, String> {
        let spec = (self.layer, self.datatype);
        let first = |what: &str| {
            self.points
                .first()
                .copied()
                .ok_or_else(|| format!("{what} with no XY"))
        };
        Ok(Some(match self.kind {
            BOUNDARY | BOX => Element::Polygon {
                spec,
                points: self.points,
            },
            PATH => Element::Path {
                spec,
                width: self.width,
                kind: self.path_kind,
                begin: self.begin,
                end: self.end,
                points: self.points,
            },
            TEXT => Element::Text {
                spec,
                text: self.text,
                at: first("a text")?,
            },
            SREF => Element::Cell {
                name: self.name,
                place: Place {
                    at: first("an SREF")?,
                    ..self.place
                },
                array: None,
            },
            AREF => {
                let (columns, rows) = self.array.ok_or("an AREF with no COLROW")?;
                if self.points.len() < 3 {
                    return Err("an AREF with fewer than three points".to_owned());
                }
                Element::Cell {
                    name: self.name,
                    place: Place {
                        at: self.points[0],
                        ..self.place
                    },
                    array: Some(Array {
                        columns,
                        rows,
                        column_end: self.points[1],
                        row_end: self.points[2],
                    }),
                }
            }
            _ => return Ok(None),
        }))
    }
}

fn text_of(data: &[u8]) -> String {
    String::from_utf8_lossy(data)
        .trim_end_matches('\0')
        .to_owned()
}

fn int2(data: &[u8]) -> Result<i16, String> {
    data.get(..2)
        .map(|bytes| i16::from_be_bytes([bytes[0], bytes[1]]))
        .ok_or_else(|| "a short record".to_owned())
}

fn int4(data: &[u8]) -> Result<i32, String> {
    data.get(..4)
        .map(|bytes| i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        .ok_or_else(|| "a short record".to_owned())
}

impl Library {
    /// A library read from its bytes.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let mut library = Self::default();
        let mut cell: Option<(String, Vec<Element>)> = None;
        let mut element: Option<Reading> = None;
        let mut at = 0;
        let mut started = false;
        while at + 4 <= bytes.len() {
            let length = usize::from(u16::from_be_bytes([bytes[at], bytes[at + 1]]));
            let kind = bytes[at + 2];
            if length < 4 || at + length > bytes.len() {
                if length == 0 && started {
                    break; // Padding after the end.
                }
                return Err(format!("not GDS: a record of {length} bytes at byte {at}"));
            }
            let data = &bytes[at + 4..at + length];
            at += length;
            if !started {
                if kind != HEADER {
                    return Err("not GDS: it does not start with a HEADER".to_owned());
                }
                started = true;
                continue;
            }
            match kind {
                BGNLIB => {}
                LIBNAME => library.name = text_of(data),
                UNITS => {
                    if data.len() < 16 {
                        return Err("UNITS too short".to_owned());
                    }
                    library.unit = real(&data[8..16]);
                }
                ENDLIB => break,
                BGNSTR => cell = Some((String::new(), Vec::new())),
                STRNAME => {
                    if let Some((name, _)) = &mut cell {
                        *name = text_of(data);
                    }
                }
                ENDSTR => {
                    let (name, elements) = cell.take().ok_or("ENDSTR outside a cell")?;
                    library.cells.insert(name, elements);
                }
                BOUNDARY | PATH | SREF | AREF | TEXT | BOX | NODE => {
                    element = Some(Reading {
                        kind,
                        ..Reading::default()
                    });
                }
                ENDEL => {
                    let reading = element.take().ok_or("ENDEL outside an element")?;
                    if let Some(done) = reading.finish()? {
                        cell.as_mut()
                            .ok_or("an element outside a cell")?
                            .1
                            .push(done);
                    }
                }
                _ => {
                    let Some(reading) = &mut element else {
                        continue;
                    };
                    match kind {
                        LAYER => reading.layer = int2(data)? as u16,
                        DATATYPE | TEXTTYPE | BOXTYPE => reading.datatype = int2(data)? as u16,
                        WIDTH => reading.width = int4(data)?,
                        PATHTYPE => reading.path_kind = int2(data)?,
                        BGNEXTN => reading.begin = int4(data)?,
                        ENDEXTN => reading.end = int4(data)?,
                        XY => {
                            reading.points = data
                                .as_chunks::<8>()
                                .0
                                .iter()
                                .map(|pair| Ok((int4(&pair[..4])?, int4(&pair[4..])?)))
                                .collect::<Result<_, String>>()?;
                        }
                        SNAME => reading.name = text_of(data),
                        STRING => reading.text = text_of(data),
                        STRANS => reading.place.mirror = int2(data)? as u16 & 0x8000 != 0,
                        MAG if data.len() >= 8 => reading.place.scale = Some(real(data)),
                        ANGLE if data.len() >= 8 => reading.place.angle = real(data),
                        COLROW => {
                            reading.array =
                                Some((i32::from(int2(data)?), i32::from(int2(&data[2..])?)))
                        }
                        _ => {}
                    }
                }
            }
        }
        if !started {
            return Err("not GDS: empty".to_owned());
        }
        if library.unit == 0.0 {
            library.unit = 1e-9;
        }
        Ok(library)
    }

    /// The cells, by name.
    pub fn cell_names(&self) -> impl Iterator<Item = &str> {
        self.cells.keys().map(String::as_str)
    }

    /// The top cell: the one no other places, and of several such, the
    /// one with the most under it.
    pub fn top(&self) -> Option<&str> {
        let placed: HashSet<&str> = self
            .cells
            .values()
            .flatten()
            .filter_map(|element| match element {
                Element::Cell { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        let mut sizes = HashMap::new();
        self.cells
            .keys()
            .filter(|name| !placed.contains(name.as_str()))
            .max_by_key(|name| {
                (
                    self.size(name, &mut sizes),
                    std::cmp::Reverse(name.as_str()),
                )
            })
            .map(String::as_str)
    }

    /// How many elements a cell holds, those under it counted.
    fn size<'a>(&'a self, name: &'a str, sizes: &mut HashMap<&'a str, u64>) -> u64 {
        if let Some(&size) = sizes.get(name) {
            return size;
        }
        sizes.insert(name, 0); // A cell that places itself counts nothing more.
        let mut size = 0;
        for element in self.cells.get(name).into_iter().flatten() {
            size += match element {
                Element::Cell { name, array, .. } => {
                    let copies = array.map_or(1, |array| {
                        u64::from(array.columns.unsigned_abs())
                            * u64::from(array.rows.unsigned_abs())
                    });
                    copies * self.size(name, sizes)
                }
                _ => 1,
            };
        }
        sizes.insert(name, size);
        size
    }

    /// The bounding box of the shapes of a layer in a cell, those under it
    /// counted, in the cell's own coordinates.
    pub fn cell_box(&self, cell: &str, spec: Option<Spec>) -> Option<[i32; 4]> {
        let flat = self.flatten_cell(cell).ok()?;
        let mut bounds: Option<[i32; 4]> = None;
        for (_, shapes) in flat
            .shapes
            .iter()
            .filter(|(each, _)| spec.is_none_or(|spec| **each == spec))
        {
            for &(x, y) in &shapes.points {
                let b = bounds.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
        bounds
    }

    /// The top cell flattened.
    pub fn flatten(&self) -> Result<Flat, String> {
        let top = self.top().ok_or("the library has no cells")?.to_owned();
        self.flatten_cell(&top)
    }

    /// A cell flattened.
    pub fn flatten_cell(&self, top: &str) -> Result<Flat, String> {
        let mut flat = Flat {
            top: top.to_owned(),
            ..Flat::default()
        };
        let mut path = Vec::new();
        self.place(top, &Transform::IDENTITY, &mut flat, &mut path, true)?;
        Ok(flat)
    }

    fn place<'a>(
        &'a self,
        name: &'a str,
        transform: &Transform,
        flat: &mut Flat,
        path: &mut Vec<&'a str>,
        top: bool,
    ) -> Result<(), String> {
        let elements = self
            .cells
            .get(name)
            .ok_or_else(|| format!("no cell `{name}`"))?;
        if path.contains(&name) {
            return Err(format!("the cell `{name}` places itself"));
        }
        path.push(name);
        for element in elements {
            match element {
                Element::Polygon { spec, points } => {
                    flat.shapes
                        .entry(*spec)
                        .or_default()
                        .push(points.iter().map(|&point| transform.point(point)).collect());
                }
                Element::Path {
                    spec,
                    width,
                    kind,
                    begin,
                    end,
                    points,
                } => {
                    let outline = path_outline(points, *width, *kind, *begin, *end);
                    flat.shapes.entry(*spec).or_default().push(
                        outline
                            .iter()
                            .map(|&point| transform.point(point))
                            .collect(),
                    );
                }
                Element::Text { spec, text, at, .. } => {
                    flat.texts.push(Text {
                        spec: *spec,
                        text: text.clone(),
                        at: transform.point(*at),
                    });
                }
                Element::Cell {
                    name: cell,
                    place,
                    array,
                } => {
                    let origins: Vec<(f64, f64)> = match array {
                        None => vec![(f64::from(place.at.0), f64::from(place.at.1))],
                        Some(array) => {
                            let (columns, rows) = (array.columns.max(1), array.rows.max(1));
                            let origin = (f64::from(place.at.0), f64::from(place.at.1));
                            let column = (
                                (f64::from(array.column_end.0) - origin.0) / f64::from(columns),
                                (f64::from(array.column_end.1) - origin.1) / f64::from(columns),
                            );
                            let row = (
                                (f64::from(array.row_end.0) - origin.0) / f64::from(rows),
                                (f64::from(array.row_end.1) - origin.1) / f64::from(rows),
                            );
                            (0..rows)
                                .flat_map(|j| {
                                    (0..columns).map(move |i| {
                                        (
                                            origin.0
                                                + f64::from(i) * column.0
                                                + f64::from(j) * row.0,
                                            origin.1
                                                + f64::from(i) * column.1
                                                + f64::from(j) * row.1,
                                        )
                                    })
                                })
                                .collect()
                        }
                    };
                    for origin in origins {
                        let inner = transform.then(&Transform::of(place, origin));
                        if top {
                            flat.instances.push(Instance {
                                cell: cell.clone(),
                                transform: inner,
                            });
                        }
                        self.place(cell, &inner, flat, path, false)?;
                    }
                }
            }
        }
        path.pop();
        Ok(())
    }
}

/// A path's outline: each side offset by half its width, the corners
/// mitred, the ends flush (type 0), out by half the width (types 1 and
/// 2; a round end drawn square), or as the path says (type 4).
pub fn path_outline(
    points: &[(i32, i32)],
    width: i32,
    kind: i16,
    begin: i32,
    end: i32,
) -> Vec<(i32, i32)> {
    let mut points: Vec<(f64, f64)> = points
        .iter()
        .map(|&(x, y)| (f64::from(x), f64::from(y)))
        .collect();
    points.dedup();
    let half = f64::from(width.abs()) / 2.0;
    if points.len() < 2 || half == 0.0 {
        return Vec::new();
    }
    let (out_begin, out_end) = match kind {
        1 | 2 => (half, half),
        4 => (f64::from(begin), f64::from(end)),
        _ => (0.0, 0.0),
    };
    let unit = |from: (f64, f64), to: (f64, f64)| {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx.hypot(dy);
        (dx / length, dy / length)
    };
    let last = points.len() - 1;
    let first_direction = unit(points[0], points[1]);
    points[0] = (
        points[0].0 - first_direction.0 * out_begin,
        points[0].1 - first_direction.1 * out_begin,
    );
    let last_direction = unit(points[last - 1], points[last]);
    points[last] = (
        points[last].0 + last_direction.0 * out_end,
        points[last].1 + last_direction.1 * out_end,
    );
    // Each side: at each point, where the offset lines of the segments
    // either side of it meet.
    let side = |sign: f64| -> Vec<(f64, f64)> {
        (0..=last)
            .map(|at| {
                let before = if at > 0 {
                    Some(unit(points[at - 1], points[at]))
                } else {
                    None
                };
                let after = if at < last {
                    Some(unit(points[at], points[at + 1]))
                } else {
                    None
                };
                let normal = |(dx, dy): (f64, f64)| (-dy * sign, dx * sign);
                match (before, after) {
                    (Some(one), Some(two)) => {
                        let (n1, n2) = (normal(one), normal(two));
                        let sum = (n1.0 + n2.0, n1.1 + n2.1);
                        let dot = n1.0 * sum.0 + n1.1 * sum.1;
                        if dot.abs() < 1e-9 {
                            (points[at].0 + n1.0 * half, points[at].1 + n1.1 * half)
                        } else {
                            (
                                points[at].0 + sum.0 * half / dot,
                                points[at].1 + sum.1 * half / dot,
                            )
                        }
                    }
                    (Some(only), None) | (None, Some(only)) => {
                        let n = normal(only);
                        (points[at].0 + n.0 * half, points[at].1 + n.1 * half)
                    }
                    (None, None) => points[at],
                }
            })
            .collect()
    };
    let mut outline = side(1.0);
    outline.extend(side(-1.0).into_iter().rev());
    outline
        .into_iter()
        .map(|(x, y)| (x.round() as i32, y.round() as i32))
        .collect()
}

/// The area a layer covers, each place once however many shapes are on
/// it, in square database units; `None` if a shape has an edge neither
/// across nor up.
pub fn covered_area(shapes: &Shapes) -> Option<i128> {
    // Each edge across, with which way it goes: under an anticlockwise
    // polygon, along the bottom (+1); along the top, back (-1).
    let mut edges = Vec::new();
    for at in 0..shapes.len() {
        let polygon = shapes.polygon(at);
        for (index, &(x0, y0)) in polygon.iter().enumerate() {
            let (x1, y1) = polygon[(index + 1) % polygon.len()];
            if x0 != x1 && y0 != y1 {
                return None;
            }
            if y0 == y1 && x0 != x1 {
                edges.push((x0.min(x1), x0.max(x1), y0, if x1 > x0 { 1i32 } else { -1 }));
            }
        }
    }
    let mut xs: Vec<i32> = edges.iter().flat_map(|edge| [edge.0, edge.1]).collect();
    xs.sort_unstable();
    xs.dedup();
    edges.sort_unstable_by_key(|edge| edge.0);
    let mut area = 0i128;
    let mut next = 0;
    let mut active: Vec<(i32, i32, i32, i32)> = Vec::new();
    let mut crossing = Vec::new();
    for slab in xs.windows(2) {
        let (left, right) = (slab[0], slab[1]);
        while next < edges.len() && edges[next].0 <= left {
            active.push(edges[next]);
            next += 1;
        }
        active.retain(|edge| edge.1 > left);
        crossing.clear();
        crossing.extend(
            active
                .iter()
                .filter(|edge| edge.1 >= right)
                .map(|edge| (edge.2, edge.3)),
        );
        crossing.sort_unstable();
        let (mut winding, mut from, mut length) = (0, 0i64, 0i64);
        for &(y, turn) in &crossing {
            let was = winding;
            winding += turn;
            if was <= 0 && winding > 0 {
                from = i64::from(y);
            } else if was > 0 && winding <= 0 {
                length += i64::from(y) - from;
            }
        }
        area += i128::from(length) * i128::from(i64::from(right) - i64::from(left));
    }
    Some(area)
}
