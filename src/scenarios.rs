use std::hint::{black_box, spin_loop};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::{baseline, mutex::Mutex, rwlock::RwLock, spin::SpinLock};

#[derive(Clone, Copy)]
pub enum Implementation {
    Mutex,
    Spin,
    Std,
}

pub struct MutexResult {
    pub total: u64,
    pub expected: u64,
    pub max_inside: usize,
    pub elapsed: Duration,
    pub park_count: Option<u64>,
}

fn overflow() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "слишком большое число операций или потоков",
    )
}

fn operations(threads: usize, iterations: u64) -> io::Result<u64> {
    u64::try_from(threads)
        .ok()
        .and_then(|threads| threads.checked_mul(iterations))
        .ok_or_else(overflow)
}

fn parallel(threads: usize, work: impl Fn(usize) + Sync) -> io::Result<Duration> {
    let start = AtomicBool::new(false);
    thread::scope(|scope| {
        let mut workers = Vec::new();
        let mut spawn_result = Ok(());
        for index in 0..threads {
            let start = &start;
            let work = &work;
            match thread::Builder::new().spawn_scoped(scope, move || {
                while !start.load(Ordering::Acquire) {
                    thread::yield_now();
                }
                work(index);
            }) {
                Ok(worker) => workers.push(worker),
                Err(error) => {
                    spawn_result = Err(error);
                    break;
                }
            }
        }
        let started = Instant::now();
        start.store(true, Ordering::Release);
        for worker in workers {
            worker.join().expect("сбой рабочего потока");
        }
        spawn_result.map(|()| started.elapsed())
    })
}

pub(crate) fn count_parallel(
    threads: usize,
    iterations: u64,
    step: impl Fn() + Sync,
) -> io::Result<Duration> {
    parallel(threads, |_| {
        for _ in 0..iterations {
            step();
        }
    })
}

pub fn mutex(
    implementation: Implementation,
    threads: usize,
    iterations: u64,
) -> io::Result<MutexResult> {
    let expected = operations(threads, iterations)?;
    let stats = Activity::default();
    let (total, elapsed, park_count) = match implementation {
        Implementation::Mutex => {
            let count = Mutex::new(0);
            let elapsed =
                count_parallel(threads, iterations, || stats.increment(&mut count.lock()))?;
            let total = *count.lock();
            (total, elapsed, Some(count.park_count()))
        }
        Implementation::Spin => {
            let count = SpinLock::new(0);
            let elapsed =
                count_parallel(threads, iterations, || stats.increment(&mut count.lock()))?;
            let total = *count.lock();
            (total, elapsed, None)
        }
        Implementation::Std => {
            let (total, elapsed) = baseline::count(threads, iterations, &stats)?;
            (total, elapsed, None)
        }
    };

    Ok(MutexResult {
        total,
        expected,
        max_inside: stats.peak(),
        elapsed,
        park_count,
    })
}

pub fn trylock() -> io::Result<usize> {
    let mut checks = 0;
    let mut check = |success| {
        if success {
            checks += 1;
            Ok(())
        } else {
            Err(io::Error::other("проверка try_lock завершилась ошибкой"))
        }
    };

    let mutex = Mutex::new(0);
    let held = mutex.try_lock();
    check(held.is_some())?;
    check(mutex.try_lock().is_none())?;
    drop(held);
    check(mutex.try_lock().is_some())?;

    let spin = SpinLock::new(0);
    let held = spin.try_lock();
    check(held.is_some())?;
    check(spin.try_lock().is_none())?;
    drop(held);
    check(spin.try_lock().is_some())?;

    let rwlock = RwLock::new(0);
    let reader = rwlock.try_lock_read();
    check(reader.is_some())?;
    check(rwlock.try_lock_read().is_some())?;
    check(rwlock.try_lock_write().is_none())?;
    drop(reader);
    let writer = rwlock.try_lock_write();
    check(writer.is_some())?;
    check(rwlock.try_lock_write().is_none())?;
    check(rwlock.try_lock_read().is_none())?;
    drop(writer);
    check(rwlock.try_lock_read().is_some())?;
    Ok(checks)
}

#[derive(Default)]
pub(crate) struct Activity {
    active: AtomicUsize,
    peak: AtomicUsize,
}

impl Activity {
    pub(crate) fn increment(&self, count: &mut u64) {
        self.enter();
        *count += 1;
        self.leave();
    }

    fn enter(&self) -> usize {
        let active = self.active.fetch_add(1, Ordering::Relaxed) + 1;
        if active > self.peak() {
            self.peak.fetch_max(active, Ordering::Relaxed);
        }
        active
    }

    fn leave(&self) {
        self.active.fetch_sub(1, Ordering::Relaxed);
    }

    fn active(&self) -> usize {
        self.active.load(Ordering::Relaxed)
    }

    fn peak(&self) -> usize {
        self.peak.load(Ordering::Relaxed)
    }
}

pub struct RwResult {
    pub reads: u64,
    pub writes: u64,
    pub expected_writes: u64,
    pub max_readers: usize,
    pub max_writers: usize,
    pub violations: u64,
}

pub fn rwlock(readers: usize, writers: usize, iterations: u64) -> io::Result<RwResult> {
    operations(readers, iterations)?;
    let expected_writes = operations(writers, iterations)?;
    let threads = readers.checked_add(writers).ok_or_else(overflow)?;
    let pair = RwLock::new((0_u64, 1_u64));
    let reading = Activity::default();
    let writing = Activity::default();
    let reads = AtomicU64::new(0);
    let violations = AtomicU64::new(0);

    parallel(threads, |index| {
        if index < readers {
            for _ in 0..iterations {
                let value = pair.read();
                reading.enter();
                if value.0.wrapping_add(1) != value.1 || writing.active() != 0 {
                    violations.fetch_add(1, Ordering::Relaxed);
                }
                reading.leave();
                reads.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            for _ in 0..iterations {
                let mut value = pair.write();
                if writing.enter() != 1 || reading.active() != 0 {
                    violations.fetch_add(1, Ordering::Relaxed);
                }
                value.0 = value.0.wrapping_add(1);
                black_box(&mut value.0);
                spin_loop();
                value.1 = value.1.wrapping_add(1);
                writing.leave();
            }
        }
    })?;

    let writes = pair.read().0;
    Ok(RwResult {
        reads: reads.load(Ordering::Relaxed),
        writes,
        expected_writes,
        max_readers: reading.peak(),
        max_writers: writing.peak(),
        violations: violations.load(Ordering::Relaxed),
    })
}

pub fn rw_parallel(readers: usize, hold: Duration) -> io::Result<usize> {
    let lock = RwLock::new(());
    let reading = Activity::default();
    parallel(readers, |_| {
        let _guard = lock.read();
        reading.enter();
        thread::sleep(hold);
        reading.leave();
    })?;
    Ok(reading.peak())
}

pub struct NoStarveResult {
    pub writer_acquisitions: u64,
    pub max_wait_ms: f64,
    pub total_ms: f64,
}

pub fn rw_nostarve(readers: usize, duration: Duration) -> io::Result<NoStarveResult> {
    let threads = readers.checked_add(1).ok_or_else(overflow)?;
    let lock = RwLock::new(0_u64);
    let max_wait_ns = AtomicU64::new(0);
    let elapsed = parallel(threads, |index| {
        let started = Instant::now();
        if index == 0 {
            let mut max_wait = Duration::ZERO;
            while started.elapsed() < duration {
                let waiting = Instant::now();
                let mut guard = lock.write();
                max_wait = max_wait.max(waiting.elapsed());
                *guard += 1;
                drop(guard);
                thread::yield_now();
            }
            max_wait_ns.store(
                u64::try_from(max_wait.as_nanos()).unwrap_or(u64::MAX),
                Ordering::Relaxed,
            );
        } else {
            while started.elapsed() < duration {
                black_box(*lock.read());
            }
        }
    })?;

    let writer_acquisitions = *lock.read();
    Ok(NoStarveResult {
        writer_acquisitions,
        max_wait_ms: max_wait_ns.load(Ordering::Relaxed) as f64 / 1e6,
        total_ms: elapsed.as_secs_f64() * 1e3,
    })
}
