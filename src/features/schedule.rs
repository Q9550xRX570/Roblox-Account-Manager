//! Presets that start and end at a time of the day, while the program is open.

use std::io;
use std::path::Path;

use chrono::{Datelike, Days, Duration, NaiveDateTime, NaiveTime};
use serde_json::{Value, json};

use crate::core::file::Stored;

/// How late something still happens, for example when the computer was asleep.
const LATE: Duration = Duration::minutes(10);
pub const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub preset: String,
    pub on: bool,
    /// The days it starts, Monday first.
    pub days: [bool; 7],
    /// Minutes since midnight.
    pub start: u16,
    /// A time before the start belongs to the next day.
    pub stop: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    Stop,
}

/// Reads `22:05`, `7:00` or `7`.
pub fn read_time(text: &str) -> Option<u16> {
    let (hour, minute) = text.trim().split_once([':', '.']).unwrap_or((text.trim(), "0"));
    let is_number = |text: &str| (1..=2).contains(&text.len()) && text.bytes().all(|digit| digit.is_ascii_digit());
    let number = |text: &str| is_number(text).then(|| text.parse::<u16>().ok()).flatten();
    let (hour, minute) = (number(hour)?, number(minute)?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

pub fn show_time(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

impl Entry {
    /// For example `Mon, Tue at 22:00 until 06:00`.
    pub fn describe(&self) -> String {
        let days: Vec<&str> = DAYS.iter().zip(self.days).filter(|(_, on)| *on).map(|(name, _)| *name).collect();
        let days = match days.len() {
            0 => "Never".into(),
            7 => "Every day".into(),
            _ => days.join(", "),
        };
        let stop = self.stop.map(|stop| format!(" until {}", show_time(stop))).unwrap_or_default();
        format!("{days} at {}{stop}", show_time(self.start))
    }

    fn read(data: &Value) -> Option<Self> {
        let time = |key: &str| data[key].as_str().and_then(read_time);
        let mut days = [false; 7];
        for day in data["days"].as_array()?.iter().filter_map(Value::as_u64) {
            *days.get_mut(day as usize)? = true;
        }
        let preset = data["preset"].as_str().filter(|name| !name.is_empty())?.to_owned();
        Some(Self { preset, on: data["on"] != false, days, start: time("start")?, stop: time("stop") })
    }

    fn write(&self) -> Value {
        let days: Vec<usize> = (0..7).filter(|day| self.days[*day]).collect();
        let stop = self.stop.map(show_time);
        json!({"preset": self.preset, "on": self.on, "days": days, "start": show_time(self.start), "stop": stop})
    }

    /// What happens after `last` and not after `now`, oldest first.
    fn due(&self, last: NaiveDateTime, now: NaiveDateTime) -> Vec<(NaiveDateTime, Event)> {
        let mut events = Vec::new();
        if !self.on {
            return events;
        }
        let clock = |minutes: u16| {
            NaiveTime::from_hms_opt(u32::from(minutes / 60), u32::from(minutes % 60), 0).unwrap_or_default()
        };
        // An end after midnight belongs to the day before.
        let first = last.date().checked_sub_days(Days::new(1)).unwrap_or(last.date());
        for day in first.iter_days().take_while(|day| *day <= now.date()) {
            if !self.days[day.weekday().num_days_from_monday() as usize] {
                continue;
            }
            events.push((day.and_time(clock(self.start)), Event::Start));
            if let Some(stop) = self.stop {
                let later = Days::new(u64::from(stop <= self.start));
                let day = day.checked_add_days(later).unwrap_or(day);
                events.push((day.and_time(clock(stop)), Event::Stop));
            }
        }
        events.retain(|(time, _)| last < *time && *time <= now && now - *time <= LATE);
        events.sort_by_key(|(time, _)| *time);
        events
    }
}

/// `schedule.json`
pub struct Schedule(Stored<Vec<Entry>>);

impl Schedule {
    pub fn open(data_dir: &Path) -> Self {
        let read = |data: Value| Some(data.as_array()?.iter().filter_map(Entry::read).collect());
        Self(Stored::open(data_dir.join("schedule.json"), ".schedule.", read, |entries| {
            entries.iter().map(Entry::write).collect()
        }))
    }

    pub fn list(&self) -> Vec<Entry> {
        self.0.get()
    }

    pub fn change(&self, change: impl FnOnce(&mut Vec<Entry>)) -> io::Result<()> {
        self.0.change(change)
    }

    pub fn is_on(&self) -> bool {
        self.0.with(|entries| entries.iter().any(|entry| entry.on))
    }

    /// The presets that start or end now. Nothing when the clock was turned back.
    pub fn due(&self, last: NaiveDateTime, now: NaiveDateTime) -> Vec<(String, Event)> {
        let mut events: Vec<(NaiveDateTime, Event, String)> = self.0.with(|entries| {
            let each = entries.iter().map(|entry| (entry, entry.due(last, now)));
            each.flat_map(|(entry, due)| due.into_iter().map(|(time, event)| (time, event, entry.preset.clone())))
                .collect()
        });
        // What ends makes room for what starts at the same time.
        events.sort_by_key(|(time, event, _)| (*time, *event == Event::Start));
        events.into_iter().map(|(_, event, preset)| (preset, event)).collect()
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    /// The 5th of January 2026 is a Monday.
    fn at(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 1, day).unwrap().and_hms_opt(hour, minute, 30).unwrap()
    }

    fn entry(days: &[usize], start: &str, stop: &str) -> Entry {
        let days = std::array::from_fn(|day| days.contains(&day));
        Entry { preset: "P".into(), on: true, days, start: read_time(start).unwrap(), stop: read_time(stop) }
    }

    #[test]
    fn times_are_read_and_shown() {
        for (text, time) in [("22:05", Some(1325)), (" 7 ", Some(420)), ("7.30", Some(450)), ("0:00", Some(0))] {
            assert_eq!(read_time(text), time, "{text}");
        }
        for text in ["", "24:00", "7:60", "-1", "7:5:1", "a", "007:00", "+7"] {
            assert_eq!(read_time(text), None, "{text}");
        }
        assert_eq!(entry(&[0, 2], "7:5", "").describe(), "Mon, Wed at 07:05");
        assert_eq!(entry(&[0, 1, 2, 3, 4, 5, 6], "22", "6").describe(), "Every day at 22:00 until 06:00");
    }

    #[test]
    fn a_preset_starts_and_ends_on_its_days() {
        let folder = tempfile::tempdir().unwrap();
        let schedule = Schedule::open(folder.path());
        schedule.change(|entries| entries.push(entry(&[0], "22:00", "6:00"))).unwrap();
        let due = |last, now| schedule.due(last, now).into_iter().map(|(_, event)| event).collect::<Vec<_>>();
        assert_eq!(due(at(5, 21, 59), at(5, 22, 0)), [Event::Start]);
        assert_eq!(due(at(5, 22, 0), at(5, 22, 1)), []);
        assert_eq!(due(at(6, 5, 59), at(6, 6, 0)), [Event::Stop], "it belongs to Monday");
        assert_eq!(due(at(6, 21, 59), at(6, 22, 0)), [], "not on Tuesday");
        assert_eq!(due(at(7, 5, 59), at(7, 6, 0)), []);
        // The computer was asleep.
        assert_eq!(due(at(5, 20, 0), at(5, 22, 9)), [Event::Start]);
        assert_eq!(due(at(5, 20, 0), at(5, 22, 15)), []);
        assert_eq!(due(at(5, 22, 5), at(5, 21, 0)), [], "the clock was turned back");

        schedule.change(|entries| entries.push(entry(&[0], "20:00", "22:00"))).unwrap();
        assert_eq!(due(at(5, 21, 59), at(5, 22, 0)), [Event::Stop, Event::Start]);
        assert_eq!(Schedule::open(folder.path()).list(), schedule.list());
        schedule.change(|entries| entries.iter_mut().for_each(|entry| entry.on = false)).unwrap();
        assert!(!schedule.is_on());
        assert_eq!(due(at(5, 21, 59), at(5, 22, 0)), []);
    }
}
