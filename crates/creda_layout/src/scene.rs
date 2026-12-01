//! A layout to look at, however big: each cell's shapes kept once, in its
//! own coordinates, with where it places other cells, and what a view
//! shows found through an index, not by going through all of it.
//!
//! A view is asked for by its rectangle and how many GDS units a pixel is.
//! What it gives is bounded by what it shows, not by the chip:
//!
//! - a shape smaller than half a pixel is left out;
//! - a placed cell smaller than a few pixels is a box, its insides not
//!   gone into;
//! - only what is in the rectangle is looked at: a cell with many shapes
//!   or many cells placed in it has a grid of where they are;
//! - if what is left would still be more points than a budget, both
//!   sizes are doubled until it is not.
//!
//! Flattening a chip of fifteen thousand cells makes two million polygons;
//! a view of all of it here is its routing and some thirty thousand boxes.

use std::collections::HashMap;

use crate::gds::{Element, Library, Spec, Transform, path_outline, twice_area};

/// A pixel's half: smaller shapes are not drawn.
const LEAST_PX: f64 = 0.5;
/// A placed cell smaller than this many pixels is drawn as its box.
const BOX_PX: f64 = 6.0;
/// The most points a view gives; past it, both sizes above are doubled.
pub const BUDGET: usize = 1_500_000;
/// A cell with more shapes and placements than this has a grid.
const INDEXED: usize = 256;

/// `[x0, y0, x1, y1]`.
pub type Rect = [f64; 4];

fn meets(a: &Rect, b: &Rect) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

fn larger(rect: &Rect) -> f64 {
    (rect[2] - rect[0]).max(rect[3] - rect[1])
}

/// The box of a rectangle mapped by `t`.
fn mapped(t: &Transform, rect: &Rect) -> Rect {
    let corners = [
        t.apply((rect[0], rect[1])),
        t.apply((rect[2], rect[1])),
        t.apply((rect[0], rect[3])),
        t.apply((rect[2], rect[3])),
    ];
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in corners {
        out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
    }
    out
}

fn union(a: Option<Rect>, b: &Rect) -> Rect {
    match a {
        None => *b,
        Some(a) => [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ],
    }
}

fn bounds_of(points: &[(i32, i32)]) -> Rect {
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for &(x, y) in points {
        let (x, y) = (f64::from(x), f64::from(y));
        out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
    }
    out
}

struct Shape {
    layer: usize,
    bounds: Rect,
    points: Vec<(i32, i32)>,
}

struct Label {
    layer: usize,
    text: String,
    at: (i32, i32),
}

struct Placed {
    cell: usize,
    transform: Transform,
    /// Its box in the placing cell's coordinates; none if it is empty.
    bounds: Option<Rect>,
}

/// Where a cell's items are: a uniform grid over its box. An item is in
/// every bucket it overlaps, and is given once by a query, from the first
/// bucket of the query that it is in.
struct Grid {
    origin: (f64, f64),
    step: (f64, f64),
    columns: usize,
    rows: usize,
    buckets: Vec<Vec<u32>>,
}

impl Grid {
    fn new(bounds: Rect, items: &[Rect]) -> Self {
        let side = (items.len() as f64).sqrt().ceil().clamp(1.0, 1024.0) as usize;
        let width = (bounds[2] - bounds[0]).max(1.0);
        let height = (bounds[3] - bounds[1]).max(1.0);
        let mut grid = Self {
            origin: (bounds[0], bounds[1]),
            step: (width / side as f64, height / side as f64),
            columns: side,
            rows: side,
            buckets: vec![Vec::new(); side * side],
        };
        for (at, rect) in items.iter().enumerate() {
            let (c0, r0, c1, r1) = grid.span(rect);
            for row in r0..=r1 {
                for column in c0..=c1 {
                    grid.buckets[row * grid.columns + column].push(at as u32);
                }
            }
        }
        grid
    }

    /// The buckets a rectangle covers: first and last column and row.
    fn span(&self, rect: &Rect) -> (usize, usize, usize, usize) {
        let column = |x: f64| {
            (((x - self.origin.0) / self.step.0).floor().max(0.0) as usize).min(self.columns - 1)
        };
        let row = |y: f64| {
            (((y - self.origin.1) / self.step.1).floor().max(0.0) as usize).min(self.rows - 1)
        };
        (column(rect[0]), row(rect[1]), column(rect[2]), row(rect[3]))
    }

    /// Each item that may meet `rect`, once.
    fn query(&self, rect: &Rect, items: &[Rect], each: &mut dyn FnMut(usize) -> bool) -> bool {
        let (c0, r0, c1, r1) = self.span(rect);
        for row in r0..=r1 {
            for column in c0..=c1 {
                for &item in &self.buckets[row * self.columns + column] {
                    let item = item as usize;
                    // Given from the first bucket of the query it is in.
                    let (ic0, ir0, _, _) = self.span(&items[item]);
                    if (ic0.max(c0), ir0.max(r0)) != (column, row) {
                        continue;
                    }
                    if !each(item) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

struct Cell {
    name: String,
    shapes: Vec<Shape>,
    labels: Vec<Label>,
    placed: Vec<Placed>,
    bounds: Option<Rect>,
    /// The boxes of its shapes then of its placed cells, and their grid,
    /// when it has many.
    items: Vec<Rect>,
    grid: Option<Grid>,
}

/// What a view shows.
#[derive(Debug, Default)]
pub struct Drawn {
    /// For each layer, its polygons: how many points, then each x and y.
    pub layers: Vec<Vec<i32>>,
    /// Cells drawn as their boxes: x0, y0, x1, y1 each.
    pub boxes: Vec<i32>,
    /// Labels: layer, text, where.
    pub labels: Vec<(usize, String, i32, i32)>,
    pub polygons: usize,
    pub points: usize,
    /// The smallest shape drawn, and the smallest cell gone into, in GDS
    /// units: larger than asked when the budget made them so.
    pub least: f64,
    pub opened: f64,
}

/// A chip to look at.
pub struct Scene {
    cells: Vec<Cell>,
    top: usize,
    /// The layers, in order.
    pub specs: Vec<Spec>,
    /// For each layer, how many polygons and labels the whole chip has.
    pub polygons: Vec<u64>,
    pub labels: Vec<u64>,
}

impl Scene {
    pub fn new(library: &Library) -> Result<Self, String> {
        let top = library.top().ok_or("the library has no cells")?.to_owned();
        let ids: HashMap<&str, usize> = library
            .cells
            .keys()
            .enumerate()
            .map(|(at, name)| (name.as_str(), at))
            .collect();
        let mut specs: Vec<Spec> = Vec::new();
        for element in library.cells.values().flatten() {
            match element {
                Element::Polygon { spec, .. }
                | Element::Path { spec, .. }
                | Element::Text { spec, .. } => specs.push(*spec),
                Element::Cell { .. } => {}
            }
        }
        specs.sort_unstable();
        specs.dedup();
        let layer = |spec: &Spec| specs.binary_search(spec).expect("a layer seen");

        let mut cells = Vec::with_capacity(library.cells.len());
        for (name, elements) in &library.cells {
            let mut cell = Cell {
                name: name.clone(),
                shapes: Vec::new(),
                labels: Vec::new(),
                placed: Vec::new(),
                bounds: None,
                items: Vec::new(),
                grid: None,
            };
            for element in elements {
                match element {
                    Element::Polygon { spec, points } => cell.add(layer(spec), points.clone()),
                    Element::Path {
                        spec,
                        width,
                        kind,
                        begin,
                        end,
                        points,
                    } => cell.add(
                        layer(spec),
                        path_outline(points, *width, *kind, *begin, *end),
                    ),
                    Element::Text { spec, text, at } => cell.labels.push(Label {
                        layer: layer(spec),
                        text: text.clone(),
                        at: *at,
                    }),
                    Element::Cell {
                        name: placed,
                        place,
                        array,
                    } => {
                        let id = *ids
                            .get(placed.as_str())
                            .ok_or_else(|| format!("no cell `{placed}`"))?;
                        let origin = (f64::from(place.at.0), f64::from(place.at.1));
                        let origins: Vec<(f64, f64)> = match array {
                            None => vec![origin],
                            Some(array) => {
                                let (columns, rows) = (array.columns.max(1), array.rows.max(1));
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
                                            let (i, j) = (f64::from(i), f64::from(j));
                                            (
                                                origin.0 + i * column.0 + j * row.0,
                                                origin.1 + i * column.1 + j * row.1,
                                            )
                                        })
                                    })
                                    .collect()
                            }
                        };
                        for origin in origins {
                            cell.placed.push(Placed {
                                cell: id,
                                transform: Transform::of(place, origin),
                                bounds: None,
                            });
                        }
                    }
                }
            }
            cells.push(cell);
        }

        let mut scene = Self {
            top: ids[top.as_str()],
            polygons: vec![0; specs.len()],
            labels: vec![0; specs.len()],
            specs,
            cells,
        };
        // Boxes from the bottom up; a cell that places itself refused.
        let mut state = vec![0u8; scene.cells.len()];
        for id in 0..scene.cells.len() {
            scene.bound(id, &mut state)?;
        }
        for cell in &mut scene.cells {
            cell.items = cell
                .shapes
                .iter()
                .map(|shape| shape.bounds)
                .chain(
                    cell.placed
                        .iter()
                        .map(|placed| placed.bounds.unwrap_or([0.0; 4])),
                )
                .collect();
            if cell.items.len() > INDEXED
                && let Some(bounds) = cell.bounds
            {
                cell.grid = Some(Grid::new(bounds, &cell.items));
            }
        }
        // How many of each the whole chip has.
        let mut counts: Vec<Option<(Vec<u64>, Vec<u64>)>> = vec![None; scene.cells.len()];
        let (polygons, labels) = scene.count(scene.top, &mut counts);
        scene.polygons = polygons;
        scene.labels = labels;
        Ok(scene)
    }

    fn bound(&mut self, id: usize, state: &mut [u8]) -> Result<Option<Rect>, String> {
        match state[id] {
            2 => return Ok(self.cells[id].bounds),
            1 => return Err(format!("the cell `{}` places itself", self.cells[id].name)),
            _ => {}
        }
        state[id] = 1;
        let mut bounds: Option<Rect> = None;
        for shape in &self.cells[id].shapes {
            bounds = Some(union(bounds, &shape.bounds));
        }
        for label in &self.cells[id].labels {
            let (x, y) = (f64::from(label.at.0), f64::from(label.at.1));
            bounds = Some(union(bounds, &[x, y, x, y]));
        }
        for at in 0..self.cells[id].placed.len() {
            let (child, transform) = (
                self.cells[id].placed[at].cell,
                self.cells[id].placed[at].transform,
            );
            if let Some(inner) = self.bound(child, state)? {
                let rect = mapped(&transform, &inner);
                self.cells[id].placed[at].bounds = Some(rect);
                bounds = Some(union(bounds, &rect));
            }
        }
        self.cells[id].bounds = bounds;
        state[id] = 2;
        Ok(bounds)
    }

    fn count(
        &self,
        id: usize,
        counts: &mut Vec<Option<(Vec<u64>, Vec<u64>)>>,
    ) -> (Vec<u64>, Vec<u64>) {
        if let Some(found) = &counts[id] {
            return found.clone();
        }
        let mut polygons = vec![0u64; self.specs.len()];
        let mut labels = vec![0u64; self.specs.len()];
        for shape in &self.cells[id].shapes {
            polygons[shape.layer] += 1;
        }
        for label in &self.cells[id].labels {
            labels[label.layer] += 1;
        }
        for placed in &self.cells[id].placed {
            let (inner_polygons, inner_labels) = self.count(placed.cell, counts);
            for at in 0..self.specs.len() {
                polygons[at] += inner_polygons[at];
                labels[at] += inner_labels[at];
            }
        }
        counts[id] = Some((polygons.clone(), labels.clone()));
        (polygons, labels)
    }

    /// The top cell's name.
    pub fn top(&self) -> &str {
        &self.cells[self.top].name
    }

    /// The box of everything, in GDS units.
    pub fn bounds(&self) -> Option<Rect> {
        self.cells[self.top].bounds
    }

    /// The cells the top cell places, each with where.
    pub fn placements(&self) -> impl Iterator<Item = (&str, &Transform)> {
        self.cells[self.top]
            .placed
            .iter()
            .map(|placed| (self.cells[placed.cell].name.as_str(), &placed.transform))
    }

    /// What a view of `view` shows, `per_pixel` GDS units a pixel; its
    /// labels too if asked for.
    pub fn draw(&self, view: Rect, per_pixel: f64, labels: bool) -> Drawn {
        let mut least = per_pixel.max(f64::MIN_POSITIVE) * LEAST_PX;
        let mut opened = per_pixel.max(f64::MIN_POSITIVE) * BOX_PX;
        for _ in 0..40 {
            let mut drawn = Drawn {
                layers: vec![Vec::new(); self.specs.len()],
                least,
                opened,
                ..Drawn::default()
            };
            if self.visit(
                self.top,
                &Transform::IDENTITY,
                &view,
                &view,
                labels,
                &mut drawn,
            ) {
                return drawn;
            }
            least *= 2.0;
            opened *= 2.0;
        }
        Drawn {
            layers: vec![Vec::new(); self.specs.len()],
            ..Drawn::default()
        }
    }

    /// One cell, placed by `transform`, `local` the view in its own
    /// coordinates. False when the budget is spent.
    fn visit(
        &self,
        id: usize,
        transform: &Transform,
        view: &Rect,
        local: &Rect,
        labels: bool,
        drawn: &mut Drawn,
    ) -> bool {
        let cell = &self.cells[id];
        let shapes = cell.shapes.len();
        let mirrored = transform.a * transform.d - transform.b * transform.c < 0.0;
        let each = |item: usize, drawn: &mut Drawn| -> bool {
            if item < shapes {
                let shape = &cell.shapes[item];
                let rect = mapped(transform, &shape.bounds);
                if !meets(&rect, view) || larger(&rect) < drawn.least {
                    return true;
                }
                drawn.points += shape.points.len();
                if drawn.points > BUDGET {
                    return false;
                }
                drawn.polygons += 1;
                let out = &mut drawn.layers[shape.layer];
                out.push(shape.points.len() as i32);
                // A mirrored cell's polygons turn the other way: turned
                // back, so that overlapping ones fill as one.
                if mirrored {
                    for &point in shape.points.iter().rev() {
                        let (x, y) = transform.point(point);
                        out.extend([x, y]);
                    }
                } else {
                    for &point in &shape.points {
                        let (x, y) = transform.point(point);
                        out.extend([x, y]);
                    }
                }
                true
            } else {
                let placed = &cell.placed[item - shapes];
                let Some(bounds) = placed.bounds else {
                    return true;
                };
                let rect = mapped(transform, &bounds);
                if !meets(&rect, view) || larger(&rect) < drawn.least {
                    return true;
                }
                if larger(&rect) < drawn.opened {
                    drawn.boxes.extend(rect.map(|value| value.round() as i32));
                    drawn.points += 4;
                    return drawn.points <= BUDGET;
                }
                let inner = transform.then(&placed.transform);
                let inside = mapped(&placed.transform.inverse(), local);
                self.visit(placed.cell, &inner, view, &inside, labels, drawn)
            }
        };
        let whole = match &cell.grid {
            Some(grid) => grid.query(local, &cell.items, &mut |item| each(item, drawn)),
            None => (0..cell.items.len()).all(|item| each(item, drawn)),
        };
        if !whole {
            return false;
        }
        if labels {
            for label in &cell.labels {
                let (x, y) = transform.point(label.at);
                let (fx, fy) = (f64::from(x), f64::from(y));
                if meets(&[fx, fy, fx, fy], view) {
                    drawn.labels.push((label.layer, label.text.clone(), x, y));
                }
            }
        }
        true
    }
}

impl Cell {
    /// A polygon of its own, anticlockwise, so that overlapping ones fill
    /// as one under the non-zero rule.
    fn add(&mut self, layer: usize, mut points: Vec<(i32, i32)>) {
        if points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if points.len() < 3 {
            return;
        }
        if twice_area(&points) < 0 {
            points.reverse();
        }
        self.shapes.push(Shape {
            layer,
            bounds: bounds_of(&points),
            points,
        });
    }
}

/// A layer's polygons as `Drawn` packs them, as shapes: for the 3D view.
pub fn shapes(packed: &[i32]) -> crate::Shapes {
    let mut shapes = crate::Shapes::default();
    let mut at = 0;
    while at < packed.len() {
        let count = packed[at] as usize;
        let points = packed[at + 1..at + 1 + 2 * count]
            .chunks(2)
            .map(|xy| (xy[0], xy[1]))
            .collect();
        shapes.push(points);
        at += 1 + 2 * count;
    }
    shapes
}
