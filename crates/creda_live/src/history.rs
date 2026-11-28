//! What every signal of a run was, at every time.
//!
//! A signal's history is the list of its changes: when, and to what.
//! Three things are asked of it: the value of a signal at a time, the
//! values of all signals at a time, and a window of time cut into
//! columns for drawing, with for each column the value at its start and
//! how many changes fall inside it.
//!
//! Changes are kept in chunks. A time is kept as its distance from the
//! start of its chunk, in four bytes, and a value in as many bytes as it
//! is wide, so a change of an eight bit signal takes five bytes. A clock
//! is not kept at all: its period gives every edge.
//!
//! There is a cap on memory. Past it the oldest chunks go, and the
//! history then begins later than the run did.

use std::collections::{BinaryHeap, VecDeque};

use creda_core::value::{Value, words};

/// How many changes a chunk holds at most.
const CHUNK: usize = 1024;

/// The memory a history may take unless told otherwise: 256 MB.
pub const CAP: usize = 256 << 20;

/// A stretch of time over which an input was a clock: low at `from`,
/// an edge every half period after it, until `until` if it has ended.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Span {
    from: u64,
    until: Option<u64>,
    period: u64,
}

impl Span {
    fn covers(&self, time: u64) -> bool {
        time >= self.from && self.until.is_none_or(|until| time < until)
    }

    /// How many edges there are at times up to and including `time`.
    fn edges(&self, time: u64) -> u64 {
        if time < self.from {
            return 0;
        }
        // The last instant the span has an edge of its own at.
        let last = match self.until {
            Some(until) if until == self.from => return 0,
            Some(until) => time.min(until - 1),
            None => time,
        };
        (last - self.from) / (self.period / 2)
    }

    fn level(&self, time: u64) -> u64 {
        (time - self.from) / (self.period / 2) % 2
    }
}

struct Chunk {
    /// The time the offsets count from: that of its first change.
    base: u64,
    /// How many changes of the track came before this chunk, ever.
    rank: u64,
    offsets: Vec<u32>,
    /// The first plane of each value, `stride` bytes each.
    values: Vec<u8>,
    /// The second plane of the values that have X or Z bits, by their
    /// place in the chunk, in order.
    unknown: Vec<(u32, Box<[u8]>)>,
}

impl Chunk {
    fn bytes(&self, stride: usize) -> usize {
        let unknown: usize = self.unknown.iter().map(|(_, plane)| 4 + plane.len()).sum();
        self.offsets.len() * (4 + stride) + unknown
    }

    fn time(&self, place: usize) -> u64 {
        self.base + u64::from(self.offsets[place])
    }

    /// How many of its changes are at times up to and including `time`.
    fn upto(&self, time: u64) -> usize {
        if time < self.base {
            return 0;
        }
        let offset = u32::try_from(time - self.base).unwrap_or(u32::MAX);
        self.offsets.partition_point(|each| *each <= offset)
    }
}

/// The changes of one signal.
struct Track {
    width: u32,
    /// Bytes to a plane of a value.
    stride: usize,
    chunks: VecDeque<Chunk>,
    spans: Vec<Span>,
}

fn plane_bytes(plane: &[u64], stride: usize) -> impl Iterator<Item = u8> + '_ {
    plane
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .take(stride)
}

fn plane_words(bytes: &[u8], width: u32) -> Vec<u64> {
    let mut plane = vec![0u64; words(width)];
    for (number, byte) in bytes.iter().enumerate() {
        plane[number / 8] |= u64::from(*byte) << (number % 8 * 8);
    }
    plane
}

impl Track {
    fn new(width: u32) -> Track {
        Track {
            width,
            stride: (width as usize).div_ceil(8),
            chunks: VecDeque::new(),
            spans: Vec::new(),
        }
    }

    fn value(&self, chunk: &Chunk, place: usize) -> Value {
        let stride = self.stride;
        let first = plane_words(
            &chunk.values[place * stride..(place + 1) * stride],
            self.width,
        );
        let found = chunk
            .unknown
            .binary_search_by_key(&(place as u32), |(at, _)| *at);
        let second = match found {
            Ok(number) => plane_words(&chunk.unknown[number].1, self.width),
            Err(_) => vec![0; words(self.width)],
        };
        Value::from_planes(self.width, first, second)
    }

    /// The time of the last change kept.
    fn last_time(&self) -> Option<u64> {
        let chunk = self.chunks.back()?;
        Some(chunk.time(chunk.offsets.len() - 1))
    }

    /// Whether the last change kept was to this value, given as the
    /// bytes of its first plane and, if it has X or Z bits, of its
    /// second. It is asked for every change recorded.
    fn last_is(&self, first: &[u8], second: Option<&[u8]>) -> bool {
        let Some(chunk) = self.chunks.back() else {
            return false;
        };
        let place = chunk.offsets.len() - 1;
        let unknown = chunk.unknown.last().filter(|(at, _)| *at as usize == place);
        chunk.values[place * self.stride..] == *first
            && unknown.map(|(_, plane)| &plane[..]) == second
    }

    /// Takes the last change away. Returns how many bytes that freed.
    fn pop(&mut self) -> usize {
        let stride = self.stride;
        let chunk = self.chunks.back_mut().expect("a change to take away");
        let place = chunk.offsets.len() - 1;
        chunk.offsets.pop();
        chunk.values.truncate(place * stride);
        let mut freed = 4 + stride;
        if chunk
            .unknown
            .last()
            .is_some_and(|(at, _)| *at as usize == place)
        {
            freed += 4 + chunk.unknown.pop().expect("just seen").1.len();
        }
        if chunk.offsets.is_empty() {
            self.chunks.pop_back();
        }
        freed
    }

    /// Adds a change after every other, its value given as for
    /// [`Track::last_is`]. Returns how many bytes it took.
    fn push(&mut self, time: u64, first: &[u8], second: Option<&[u8]>) -> usize {
        let stride = self.stride;
        let rank = self
            .chunks
            .back()
            .map_or(0, |chunk| chunk.rank + chunk.offsets.len() as u64);
        let fits = self.chunks.back().is_some_and(|chunk| {
            chunk.offsets.len() < CHUNK && time - chunk.base <= u64::from(u32::MAX)
        });
        if !fits {
            self.chunks.push_back(Chunk {
                base: time,
                rank,
                offsets: Vec::with_capacity(CHUNK),
                values: Vec::with_capacity(CHUNK * stride),
                unknown: Vec::new(),
            });
        }
        let chunk = self.chunks.back_mut().expect("just made sure of");
        let place = chunk.offsets.len();
        chunk.offsets.push((time - chunk.base) as u32);
        chunk.values.extend_from_slice(first);
        let mut took = 4 + stride;
        if let Some(second) = second {
            took += 4 + second.len();
            chunk.unknown.push((place as u32, second.into()));
        }
        took
    }

    /// How many changes there have ever been at times up to and
    /// including `time`, the edges of clocks among them. Changes that
    /// have been dropped count, which is what makes a difference of two
    /// ranks a count of changes between two times.
    fn rank(&self, time: u64) -> u64 {
        let edges: u64 = self.spans.iter().map(|span| span.edges(time)).sum();
        let after = self.chunks.partition_point(|chunk| chunk.base <= time);
        let stored = match after {
            0 => self.chunks.front().map_or(0, |chunk| chunk.rank),
            after => {
                let chunk = &self.chunks[after - 1];
                chunk.rank + chunk.upto(time) as u64
            }
        };
        stored + edges
    }

    /// The value at a time, if it is known: the level of a clock, or
    /// what the last change at or before the time left.
    fn at(&self, time: u64) -> Option<Value> {
        if let Some(span) = self.spans.iter().rev().find(|span| span.covers(time)) {
            return Some(Value::from_u64(1, span.level(time)));
        }
        let after = self.chunks.partition_point(|chunk| chunk.base <= time);
        if after == 0 {
            return None;
        }
        let chunk = &self.chunks[after - 1];
        Some(self.value(chunk, chunk.upto(time) - 1))
    }
}

/// One column of a window: the value at its start, if the history
/// reaches back that far, and how many changes fall after its start and
/// before the start of the next.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Column {
    pub value: Option<Value>,
    pub changes: u64,
}

pub struct History {
    tracks: Vec<Track>,
    /// The earliest time every signal is known from.
    start: u64,
    /// The time the run has reached.
    end: u64,
    bytes: usize,
    cap: usize,
}

impl History {
    /// An empty history of signals of these widths.
    pub fn new(widths: impl IntoIterator<Item = u32>) -> History {
        History {
            tracks: widths.into_iter().map(Track::new).collect(),
            start: 0,
            end: 0,
            bytes: 0,
            cap: CAP,
        }
    }

    /// The time the history is known from. Zero until the cap has made
    /// it drop its oldest part.
    pub fn start(&self) -> u64 {
        self.start
    }

    /// The time the run has reached.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// How many bytes the changes take.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn cap(&self) -> usize {
        self.cap
    }

    /// Sets the most memory the changes may take. The oldest go at once
    /// if they take more.
    pub fn set_cap(&mut self, bytes: usize) {
        self.cap = bytes;
        self.trim();
    }

    /// Says that the run has reached `time`.
    pub fn reach(&mut self, time: u64) {
        debug_assert!(time >= self.end, "time does not go back");
        self.end = time;
    }

    /// Records that a signal has a value from `time` on. Times do not
    /// go back. A second change in one instant takes the place of the
    /// first, and one that returns the signal to what it was before the
    /// instant leaves no change at all. Recording the value a signal
    /// already has does nothing.
    pub fn record(&mut self, signal: usize, time: u64, value: &Value) {
        debug_assert_eq!(value.width(), self.tracks[signal].width);
        if value.width() <= 64 {
            let word = |plane: &[u64]| plane.first().copied().unwrap_or(0);
            return self.record_word(signal, time, word(value.a_words()), word(value.b_words()));
        }
        let stride = self.tracks[signal].stride;
        let first: Vec<u8> = plane_bytes(value.a_words(), stride).collect();
        let second: Option<Vec<u8>> =
            (!value.is_known()).then(|| plane_bytes(value.b_words(), stride).collect());
        self.record_bytes(signal, time, &first, second.as_deref());
    }

    /// The same for a signal of at most 64 bits, from the two planes of
    /// its value: the bits, and which of them are X or Z. No value is
    /// built, which matters when a design has thousands of changes to
    /// an instant.
    pub fn record_word(&mut self, signal: usize, time: u64, a: u64, b: u64) {
        let stride = self.tracks[signal].stride;
        let (first, second) = (a.to_le_bytes(), b.to_le_bytes());
        let second = (b != 0).then_some(&second[..stride]);
        self.record_bytes(signal, time, &first[..stride], second);
    }

    fn record_bytes(&mut self, signal: usize, time: u64, first: &[u8], second: Option<&[u8]>) {
        self.reach(time);
        let track = &mut self.tracks[signal];
        // An input that has just stopped being a clock has a change
        // here whatever it was before it became one.
        let was_clock = track
            .spans
            .last()
            .is_some_and(|span| span.until == Some(time));
        if let Some(last) = track.last_time() {
            debug_assert!(time >= last, "time does not go back");
            if last == time {
                // A second change in the instant takes the first's place.
                self.bytes -= track.pop();
            }
        }
        if !was_clock && track.last_is(first, second) {
            return;
        }
        self.bytes += track.push(time, first, second);
        if self.bytes > self.cap {
            self.trim();
        }
    }

    /// Records that a one bit signal is a clock from `time` on: low
    /// then, with an edge every half period after.
    pub fn clock(&mut self, signal: usize, time: u64, period: u64) {
        self.reach(time);
        self.stop_clock(signal, time);
        // Going low is a change like any other, if it was not low.
        self.record(signal, time, &Value::zeros(1));
        self.tracks[signal].spans.push(Span {
            from: time,
            until: None,
            period,
        });
    }

    /// Records that a signal stops being a clock at `time`, if it was
    /// one. What it is from then on is to be recorded next.
    pub fn stop_clock(&mut self, signal: usize, time: u64) {
        self.reach(time);
        if let Some(span) = self.tracks[signal].spans.last_mut()
            && span.until.is_none()
        {
            span.until = Some(time);
        }
    }

    /// Drops the oldest chunks until the changes take three quarters of
    /// the cap or less, or there is nothing more that can go.
    fn trim(&mut self) {
        let target = self.cap / 4 * 3;
        while self.bytes > target {
            // The chunk that ends first, of the tracks that have another
            // after it.
            let oldest = self
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, track)| track.chunks.len() > 1)
                .min_by_key(|(_, track)| track.chunks[1].base);
            let Some((number, _)) = oldest else {
                return;
            };
            let track = &mut self.tracks[number];
            let chunk = track.chunks.pop_front().expect("more than one");
            self.bytes -= chunk.bytes(track.stride);
            // The signal is known from the first change still kept.
            self.start = self.start.max(track.chunks[0].base);
        }
    }

    /// The value of a signal at a time. `None` before the history
    /// starts, and for a signal with no value recorded yet. A time past
    /// the end of the run gives the value at the end.
    pub fn value_at(&self, signal: usize, time: u64) -> Option<Value> {
        if time < self.start {
            return None;
        }
        self.tracks[signal].at(time.min(self.end))
    }

    /// The value of every signal at a time.
    pub fn values_at(&self, time: u64) -> Vec<Option<Value>> {
        (0..self.tracks.len())
            .map(|signal| self.value_at(signal, time))
            .collect()
    }

    /// The time from `from` to `to` cut into `columns` columns, for one
    /// signal. Column `i` starts at `from + (to - from) * i / columns`,
    /// rounded down.
    pub fn window(&self, signal: usize, from: u64, to: u64, columns: usize) -> Vec<Column> {
        let track = &self.tracks[signal];
        let edge = |column: usize| {
            let span = u128::from(to.saturating_sub(from));
            from + (span * column as u128 / columns.max(1) as u128) as u64
        };
        let rank = |time: u64| track.rank(time.min(self.end));
        (0..columns)
            .map(|column| {
                let (start, next) = (edge(column), edge(column + 1));
                // Changes after the start and before the next start.
                let changes = match next > start && start >= self.start {
                    true => rank(next - 1) - rank(start),
                    false => 0,
                };
                Column {
                    value: self.value_at(signal, start),
                    changes,
                }
            })
            .collect()
    }

    /// Every change from the start of the history to the end of the
    /// run, in order of time and, within an instant, of signal: first
    /// the value of every signal at the start, then each change. Gives
    /// the time, the signal and the value.
    pub fn each_change(&self, visit: &mut dyn FnMut(u64, usize, Value)) {
        self.each_change_since(self.start, visit);
    }

    /// The same from a time on: first the value of every signal then,
    /// and then each change after it.
    pub fn each_change_since(&self, from: u64, visit: &mut dyn FnMut(u64, usize, Value)) {
        let from = from.max(self.start);
        let mut shown: Vec<Option<Value>> = vec![None; self.tracks.len()];
        for (signal, track) in self.tracks.iter().enumerate() {
            if let Some(value) = track.at(from) {
                shown[signal] = Some(value.clone());
                visit(from, signal, value);
            }
        }
        // Where each track's next change is: in a chunk, or an edge of a
        // clock. The heap gives the earliest, and within an instant the
        // lowest signal.
        #[derive(PartialEq, Eq, PartialOrd, Ord)]
        struct Next(std::cmp::Reverse<(u64, usize)>);
        let next_of = |signal: usize, after: u64| -> Option<u64> {
            let track = &self.tracks[signal];
            let stored = {
                let chunk = track.chunks.partition_point(|chunk| chunk.base <= after);
                let inside = chunk.checked_sub(1).and_then(|number| {
                    let chunk = &track.chunks[number];
                    let place = chunk.upto(after);
                    (place < chunk.offsets.len()).then(|| chunk.time(place))
                });
                inside.or_else(|| track.chunks.get(chunk).map(|chunk| chunk.base))
            };
            let edge = track.spans.iter().filter_map(|span| {
                let half = span.period / 2;
                let next = match after < span.from {
                    true => span.from + half,
                    false => span.from + ((after - span.from) / half + 1) * half,
                };
                span.until.is_none_or(|until| next < until).then_some(next)
            });
            stored
                .into_iter()
                .chain(edge)
                .min()
                .filter(|time| *time <= self.end)
        };
        let mut heap: BinaryHeap<Next> = (0..self.tracks.len())
            .filter_map(|signal| Some(Next(std::cmp::Reverse((next_of(signal, from)?, signal)))))
            .collect();
        while let Some(Next(std::cmp::Reverse((time, signal)))) = heap.pop() {
            let value = self.tracks[signal].at(time).expect("a change has a value");
            // An input that stops being a clock at the level it is given
            // has not changed.
            if shown[signal].as_ref() != Some(&value) {
                shown[signal] = Some(value.clone());
                visit(time, signal, value);
            }
            if let Some(next) = next_of(signal, time) {
                heap.push(Next(std::cmp::Reverse((next, signal))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_counts_its_edges() {
        let span = Span {
            from: 3,
            until: Some(23),
            period: 10,
        };
        // Edges at 8, 13 and 18; at 23 it is no longer a clock.
        let counts: Vec<u64> = [0, 3, 7, 8, 12, 13, 18, 22, 23, 100]
            .iter()
            .map(|time| span.edges(*time))
            .collect();
        assert_eq!(counts, [0, 0, 0, 1, 1, 2, 3, 3, 3, 3]);
        assert_eq!((span.level(3), span.level(8), span.level(13)), (0, 1, 0));
        assert!(span.covers(3) && span.covers(22) && !span.covers(23) && !span.covers(2));
        let open = Span {
            from: 0,
            until: None,
            period: 2,
        };
        assert_eq!(
            (open.edges(0), open.edges(1), open.edges(1000)),
            (0, 1, 1000)
        );
    }

    #[test]
    fn planes_go_to_bytes_and_back() {
        for width in [1, 7, 8, 9, 64, 65, 130] {
            let plane: Vec<u64> = (0..words(width))
                .map(|word| 0x0123_4567_89ab_cdef_u64.rotate_left(word as u32 * 8))
                .collect();
            let value = Value::from_planes(width, plane.clone(), plane);
            let stride = (width as usize).div_ceil(8);
            let bytes: Vec<u8> = plane_bytes(value.a_words(), stride).collect();
            assert_eq!(bytes.len(), stride);
            assert_eq!(plane_words(&bytes, width), value.a_words());
        }
    }
}
