//! The performance counters of Windows, the same ones the Task Manager shows.

use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::{HSTRING, PCWSTR};

/// One counter with its values for every program or device.
struct Counter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

// SAFETY: both are only names for something Windows keeps, every thread can use them, one after the other.
unsafe impl Send for Counter {}

impl Drop for Counter {
    fn drop(&mut self) {
        // SAFETY: the query belongs to this object and is closed once, together with its counter.
        unsafe { PdhCloseQuery(self.query) };
    }
}

impl Counter {
    /// `path` is in English, whatever the language of Windows is. The error is the number Windows gives.
    fn open(path: &str) -> Result<Self, u32> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: Windows writes the name of the new query.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if status != 0 {
            return Err(status);
        }
        let mut opened = Self { query, counter: PDH_HCOUNTER::default() };
        // SAFETY: the query is open, and the path lives until the call returns.
        let status = unsafe { PdhAddEnglishCounterW(query, &HSTRING::from(path), 0, &mut opened.counter) };
        if status == 0 { Ok(opened) } else { Err(status) }
    }

    /// What the counter says right now, by name. Empty without any value.
    fn read(&mut self) -> Vec<(String, u64)> {
        // SAFETY: the query is open.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return Vec::new();
        }
        let mut buffer: Vec<u64> = Vec::new();
        // There can be more programs when it is read than when its size was asked for.
        for _ in 0..4 {
            let (mut size, mut count) = (size_of_val(buffer.as_slice()) as u32, 0);
            let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let items = (!buffer.is_empty()).then_some(items);
            // SAFETY: the buffer is as large as the call is told, and lies where these records can be.
            let status =
                unsafe { PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_LARGE, &mut size, &mut count, items) };
            if status == PDH_MORE_DATA {
                buffer.resize(size as usize / 8 + 512, 0);
                continue;
            }
            let Some(items) = items.filter(|_| status == 0) else { return Vec::new() };
            // SAFETY: Windows has written so many records to the beginning of the buffer, the names are behind them.
            let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
            let valid = items
                .iter()
                .filter(|item| [PDH_CSTATUS_VALID_DATA, PDH_CSTATUS_NEW_DATA].contains(&item.FmtValue.CStatus));
            let values = valid.filter_map(|item| {
                // SAFETY: the name ends with a zero, and the number was asked for as a large one.
                let (name, value) = unsafe { (item.szName.to_string(), item.FmtValue.Anonymous.largeValue) };
                Some((name.ok()?, u64::try_from(value).ok()?))
            });
            return values.collect();
        }
        Vec::new()
    }
}

/// Measures how much memory of the graphics card every program uses.
pub struct GraphicsMeter(Counter);

impl GraphicsMeter {
    /// Nothing when Windows does not count it, for example because it is too old.
    pub fn open() -> Option<Self> {
        let counter = Counter::open("\\GPU Process Memory(*)\\Dedicated Usage");
        if let Err(status) = &counter {
            crate::say!("[WARNING] Windows does not tell the graphics memory of programs (0x{status:08X}).");
        }
        counter.ok().map(Self)
    }

    /// Bytes, by the name Windows gives to a program and a card.
    pub fn read(&mut self) -> Vec<(String, u64)> {
        self.0.read()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_are_read_again_and_again() {
        // Servers without a graphics card have no value for the real one, this one always works.
        let mut counter = Counter::open("\\Process(*)\\ID Process").unwrap();
        for _ in 0..2 {
            let values = counter.read();
            assert!(values.iter().any(|(_, id)| *id == u64::from(std::process::id())), "{values:?}");
        }
        assert!(Counter::open("\\No Such Thing(*)\\Nothing").is_err());
        if let Some(mut meter) = GraphicsMeter::open() {
            let values = meter.read();
            assert!(values.iter().all(|(name, _)| name.starts_with("pid_")), "{values:?}");
        }
    }
}
