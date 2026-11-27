//! The history against a plain model of it: lists of changes, looked
//! through from the start every time.

use creda_core::value::{Bit, Value};
use creda_live::history::{Column, History};

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn value(&mut self, width: u32) -> Value {
        // Mostly known, and often one of a few, so that repeats happen.
        let few = self.below(3) == 0;
        let unknown = self.below(8) == 0;
        Value::from_bits((0..width).map(|bit| {
            let on = if few {
                bit % 2 == 0
            } else {
                self.below(2) == 0
            };
            match (unknown && self.below(3) == 0, on) {
                (true, true) => Bit::X,
                (true, false) => Bit::Z,
                (false, true) => Bit::One,
                (false, false) => Bit::Zero,
            }
        }))
    }
}

/// One signal, as plainly as it can be kept.
#[derive(Default)]
struct Plain {
    /// Changes recorded, in order.
    stored: Vec<(u64, Value)>,
    /// Times over which it is a clock: from, until, period.
    spans: Vec<(u64, Option<u64>, u64)>,
}

impl Plain {
    fn record(&mut self, time: u64, value: &Value) {
        let was_clock = self.spans.last().is_some_and(|span| span.1 == Some(time));
        if self.stored.last().is_some_and(|(last, _)| *last == time) {
            self.stored.pop();
        }
        if !was_clock && self.stored.last().is_some_and(|(_, held)| held == value) {
            return;
        }
        self.stored.push((time, value.clone()));
    }

    /// Every edge of every span up to `end`, with the level after it.
    fn edges(&self, end: u64) -> Vec<(u64, u64)> {
        let mut edges = Vec::new();
        for (from, until, period) in &self.spans {
            let mut time = from + period / 2;
            let mut level = 1;
            while time <= end && until.is_none_or(|until| time < until) {
                edges.push((time, level));
                level = 1 - level;
                time += period / 2;
            }
        }
        edges
    }

    fn at(&self, time: u64, end: u64) -> Option<Value> {
        let time = time.min(end);
        let covering = self
            .spans
            .iter()
            .rev()
            .find(|(from, until, _)| time >= *from && until.is_none_or(|until| time < until));
        if let Some((from, _, _)) = covering {
            let edge = self
                .edges(end)
                .into_iter()
                .rfind(|(at, _)| *at <= time && at > from);
            return Some(Value::from_u64(1, edge.map_or(0, |(_, level)| level)));
        }
        let held = self.stored.iter().rfind(|(at, _)| *at <= time);
        held.map(|(_, value)| value.clone())
    }

    /// How many changes there are after `after` and before `before`.
    fn between(&self, after: u64, before: u64, end: u64) -> u64 {
        let inside = |time: u64| time > after && time < before && time <= end;
        let stored = self.stored.iter().filter(|(time, _)| inside(*time)).count();
        let edges = self
            .edges(end)
            .iter()
            .filter(|(time, _)| inside(*time))
            .count();
        (stored + edges) as u64
    }
}

struct Both {
    history: History,
    plain: Vec<Plain>,
    widths: Vec<u32>,
    time: u64,
}

/// A random run: signals of random widths, changed at random times,
/// the one bit ones now and then made clocks and stopped.
fn random_run(rng: &mut Rng, steps: usize) -> Both {
    let count = 1 + rng.below(6) as usize;
    let widths: Vec<u32> = (0..count)
        .map(|_| [1, 1, 1, 2, 8, 9, 32, 64, 65, 130][rng.below(10) as usize])
        .collect();
    let mut both = Both {
        history: History::new(widths.iter().copied()),
        plain: (0..count).map(|_| Plain::default()).collect(),
        widths,
        time: 0,
    };
    let mut clocked = vec![false; count];
    for step in 0..steps {
        // Often the same instant, sometimes a long way on: further than
        // four bytes count, but not while a clock runs, whose every edge
        // the plain lists would have to hold.
        both.time += match rng.below(10) {
            0..=3 => 0,
            4..=7 => rng.below(5),
            8 => rng.below(200),
            _ if clocked.contains(&true) => rng.below(2000),
            _ => rng.below(5_000_000_000),
        };
        let time = both.time;
        let signal = rng.below(count as u64) as usize;
        let width = both.widths[signal];
        if step < count {
            // Every signal has a value at the start, as a session gives.
            let value = rng.value(both.widths[step]);
            both.history.record(step, time, &value);
            both.plain[step].record(time, &value);
        } else if clocked[signal] {
            if rng.below(4) == 0 {
                let value = rng.value(1);
                both.history.stop_clock(signal, time);
                both.history.record(signal, time, &value);
                both.plain[signal].spans.last_mut().unwrap().1 = Some(time);
                both.plain[signal].record(time, &value);
                clocked[signal] = false;
            }
        } else if width == 1 && rng.below(6) == 0 {
            let period = 2 * (1 + rng.below(40));
            both.history.clock(signal, time, period);
            // Low from now, which is a change if it was not low.
            both.plain[signal].record(time, &Value::zeros(1));
            both.plain[signal].spans.push((time, None, period));
            clocked[signal] = true;
        } else {
            let value = rng.value(width);
            both.history.record(signal, time, &value);
            both.plain[signal].record(time, &value);
        }
    }
    both.time += rng.below(50);
    both.history.reach(both.time);
    both
}

#[test]
fn every_question_has_the_plain_answer() {
    let mut rng = Rng(11);
    let (mut values, mut columns, mut busy) = (0u64, 0u64, 0u64);
    for run in 0..300 {
        let both = random_run(&mut rng, 40 + (run % 7) * 60);
        let end = both.time;
        assert_eq!(both.history.end(), end);
        let some_time = |rng: &mut Rng| match rng.below(4) {
            0 => rng.below(end + 10),
            1 => end.saturating_sub(rng.below(300)),
            2 => rng.below(300),
            _ => both.plain[0].stored.last().map_or(0, |(time, _)| *time),
        };
        for _ in 0..40 {
            // The value of each signal at a time, and of all at once.
            let time = some_time(&mut rng);
            let all = both.history.values_at(time);
            for (signal, plain) in both.plain.iter().enumerate() {
                let wanted = plain.at(time, end);
                assert_eq!(
                    both.history.value_at(signal, time),
                    wanted,
                    "run {run}, signal {signal} at {time}"
                );
                assert_eq!(all[signal], wanted);
                values += 1;
            }
            // A window, wide or narrow, of many columns or few.
            let (a, b) = (some_time(&mut rng), some_time(&mut rng));
            let (from, to) = (a.min(b), a.max(b));
            let count = 1 + rng.below(60) as usize;
            let signal = rng.below(both.plain.len() as u64) as usize;
            let window = both.history.window(signal, from, to, count);
            assert_eq!(window.len(), count);
            let edge = |column: usize| {
                from + (u128::from(to - from) * column as u128 / count as u128) as u64
            };
            for (column, got) in window.iter().enumerate() {
                let (start, next) = (edge(column), edge(column + 1));
                let wanted = Column {
                    value: both.plain[signal].at(start, end),
                    changes: both.plain[signal].between(start, next, end),
                };
                assert_eq!(
                    *got, wanted,
                    "run {run}, signal {signal}, column {column} of {from}..{to}"
                );
                columns += 1;
                busy += u64::from(wanted.changes > 0);
            }
        }

        // Every change in order: first what each signal is at the start,
        // then each change, by time and within an instant by signal,
        // and none that changes nothing.
        let mut wanted: Vec<(u64, usize, Value)> = Vec::new();
        let mut times: Vec<(u64, usize)> = Vec::new();
        for (signal, plain) in both.plain.iter().enumerate() {
            times.extend(plain.stored.iter().map(|(time, _)| (*time, signal)));
            times.extend(plain.edges(end).iter().map(|(time, _)| (*time, signal)));
            times.extend(plain.spans.iter().map(|(from, ..)| (*from, signal)));
        }
        times.sort_unstable();
        times.dedup();
        let mut shown: Vec<Option<Value>> = vec![None; both.plain.len()];
        for (signal, plain) in both.plain.iter().enumerate() {
            if let Some(value) = plain.at(0, end) {
                shown[signal] = Some(value.clone());
                wanted.push((0, signal, value));
            }
        }
        for (time, signal) in times.into_iter().filter(|(time, _)| *time > 0) {
            let value = both.plain[signal].at(time, end).unwrap();
            if shown[signal].as_ref() != Some(&value) {
                shown[signal] = Some(value.clone());
                wanted.push((time, signal, value));
            }
        }
        let mut got = Vec::new();
        both.history
            .each_change(&mut |time, signal, value| got.push((time, signal, value)));
        assert_eq!(got, wanted, "run {run}");
    }
    println!("{values} values and {columns} columns compared, {busy} of them with changes inside");
    assert!(
        values > 30_000 && columns > 200_000 && busy > 20_000,
        "{values} {columns} {busy}"
    );
}

#[test]
fn past_the_cap_the_oldest_goes() {
    let widths = [8u32, 1, 32];
    let mut history = History::new(widths);
    let mut plain: Vec<Plain> = (0..3).map(|_| Plain::default()).collect();
    history.set_cap(40_000);
    let mut rng = Rng(5);
    let mut time = 0;
    for step in 0..60_000u64 {
        time += 1 + rng.below(3);
        // The first changes all the time, the second seldom, the third
        // now and then.
        let signal = match step % 50 {
            0 => 1,
            1..=5 => 2,
            _ => 0,
        };
        let value = match step < 3 {
            true => Value::zeros(widths[signal]),
            false => Value::from_u64(widths[signal], rng.next()),
        };
        history.record(signal, time, &value);
        plain[signal].record(time, &value);
        assert!(
            history.bytes() <= 40_000,
            "{} at step {step}",
            history.bytes()
        );
    }
    let (start, end) = (history.start(), history.end());
    println!("kept from {start} of {end}, in {} bytes", history.bytes());
    // Most of it is gone, and what is kept is a good part of the cap.
    assert!(start > end / 2 && start < end, "{start} of {end}");
    assert!(history.bytes() > 20_000);
    // And it is the oldest that went: what is kept is the last stretch
    // of the run, as long as the bytes kept allow.
    assert!(end - start > 8_000, "only {} units kept", end - start);

    // From its start on, it answers as the plain lists do.
    for _ in 0..3000 {
        let at = start + rng.below(end - start + 5);
        for (signal, plain) in plain.iter().enumerate() {
            assert_eq!(
                history.value_at(signal, at),
                plain.at(at, end),
                "signal {signal} at {at}"
            );
        }
        let to = at + rng.below(end.saturating_sub(at) + 5);
        let signal = rng.below(3) as usize;
        let count = 1 + rng.below(40) as usize;
        let edge = |column: usize| at + ((to - at) as u128 * column as u128 / count as u128) as u64;
        for (column, got) in history.window(signal, at, to, count).iter().enumerate() {
            assert_eq!(
                got.changes,
                plain[signal].between(edge(column), edge(column + 1), end)
            );
        }
    }
    // Before it, nothing is said, and no changes are counted.
    assert_eq!(history.values_at(start - 1), [None, None, None]);
    let early = history.window(0, 0, start, 10);
    assert!(
        early
            .iter()
            .all(|column| column.value.is_none() && column.changes == 0)
    );
    // The changes still come out in order, from the start kept.
    let mut last = 0;
    let mut first = Vec::new();
    history.each_change(&mut |time, signal, _| {
        assert!(time >= last && time >= start);
        if time == start {
            first.push(signal);
        }
        last = time;
    });
    assert_eq!(
        &first[..3],
        [0, 1, 2],
        "every signal has a value at the start"
    );

    // A cap too small for even one chunk of each signal cannot be met;
    // the history keeps what it must and goes on.
    history.set_cap(10);
    assert!(history.bytes() > 10 && history.bytes() < 20_000);
    assert_eq!(history.value_at(0, end), plain[0].at(end, end));
}

/// One signal busy in the first half of a run and another in the
/// second: past the cap it is the first half that goes.
#[test]
fn it_is_the_oldest_that_goes() {
    let mut history = History::new([8, 8]);
    history.set_cap(40_000);
    for time in 0..10_000u64 {
        let signal = usize::from(time >= 5_000);
        history.record(signal, time, &Value::from_u64(8, time % 251));
    }
    // 50,000 bytes were recorded. The second half is all there.
    assert!(history.bytes() <= 40_000);
    assert!(
        history.start() > 0 && history.start() < 5_000,
        "{}",
        history.start()
    );
    assert_eq!(history.window(1, 5_000, 10_000, 1)[0].changes, 4_999);
    assert_eq!(
        history.value_at(1, 5_000),
        Some(Value::from_u64(8, 5_000 % 251))
    );
    assert_eq!(
        history.value_at(0, 4_999),
        Some(Value::from_u64(8, 4_999 % 251))
    );
}

#[test]
fn an_instant_keeps_only_what_it_ends_with() {
    let mut history = History::new([4, 1]);
    let v = |number: u64| Value::from_u64(4, number);
    let changes = |history: &History| {
        let mut all = Vec::new();
        history.each_change(&mut |time, signal, value| all.push((time, signal, value.to_string())));
        all
    };
    history.record(0, 0, &v(1));
    history.record(1, 0, &Value::zeros(1));
    // Set twice at the start: only the second is the value at zero.
    history.record(0, 0, &v(2));
    assert_eq!(history.value_at(0, 0), Some(v(2)));
    // The same value again is no change.
    history.record(0, 5, &v(2));
    let bytes = history.bytes();
    assert_eq!(
        bytes,
        5 + 5,
        "a change of four bits is five bytes, of one bit five"
    );
    // Away and back within an instant is no change either.
    history.record(0, 7, &v(9));
    history.record(0, 7, &v(2));
    assert_eq!(history.bytes(), bytes);
    assert_eq!(history.window(0, 0, 7, 1)[0].changes, 0);
    // Two changes in an instant are one.
    history.record(0, 8, &v(3));
    history.record(0, 8, &v(4));
    assert_eq!(
        changes(&history),
        [
            (0, 0, "0010".to_owned()),
            (0, 1, "0".to_owned()),
            (8, 0, "0100".to_owned())
        ]
    );
    // A value with unknown bits takes its second plane too.
    history.record(0, 9, &Value::from_binary_str("1x0z").unwrap());
    assert_eq!(history.bytes(), bytes + 5 + 5 + 5);
    assert_eq!(history.value_at(0, 9).unwrap().to_string(), "1x0z");
    assert_eq!(history.value_at(0, 8), Some(v(4)));

    // A clock takes no room however long it runs, and every edge of it
    // is there.
    history.clock(1, 10, 4);
    let bytes = history.bytes();
    history.reach(1_000_010);
    assert_eq!(history.bytes(), bytes);
    assert_eq!(history.value_at(1, 11), Some(Value::zeros(1)));
    assert_eq!(history.value_at(1, 12), Some(Value::from_u64(1, 1)));
    assert_eq!(history.window(1, 10, 1_000_010, 1)[0].changes, 499_999);
    assert_eq!(
        history
            .window(1, 10, 110, 10)
            .iter()
            .map(|c| c.changes)
            .collect::<Vec<_>>(),
        [4; 10]
    );
    // Stopped at the level it has, the stop is not a change: it went
    // up at 1,000,008 and is given 1 where it would have gone down.
    history.stop_clock(1, 1_000_010);
    history.record(1, 1_000_010, &Value::from_u64(1, 1));
    history.reach(1_000_020);
    let all = changes(&history);
    assert_eq!(
        all.last().unwrap().0,
        1_000_008,
        "the last edge before the stop"
    );
    assert_eq!(history.value_at(1, 1_000_015), Some(Value::from_u64(1, 1)));
    // Made a clock again it goes low, which is a change, and then up.
    history.clock(1, 1_000_020, 10);
    history.reach(1_000_026);
    let all = changes(&history);
    let tail: Vec<(u64, String)> = all[all.len() - 2..]
        .iter()
        .map(|(time, _, value)| (*time, value.clone()))
        .collect();
    assert_eq!(
        tail,
        [(1_000_020, "0".to_owned()), (1_000_025, "1".to_owned())]
    );
}
