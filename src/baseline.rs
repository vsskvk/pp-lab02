use std::io;
use std::sync::Mutex;
use std::time::Duration;

use crate::scenarios::{Activity, count_parallel};

pub(crate) fn count(
    threads: usize,
    iterations: u64,
    stats: &Activity,
) -> io::Result<(u64, Duration)> {
    let count = Mutex::new(0);
    let elapsed = count_parallel(threads, iterations, || {
        stats.increment(&mut count.lock().expect("сбой стандартного мьютекса"));
    })?;
    let total = *count.lock().expect("сбой стандартного мьютекса");
    Ok((total, elapsed))
}
