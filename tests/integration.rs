use std::thread;
use std::time::{Duration, Instant};

use pp_lab::mutex::Mutex;
use pp_lab::rwlock::RwLock;
use pp_lab::scenarios::{self, Implementation};

#[test]
fn mutex_and_spin_keep_critical_section_exclusive() {
    for kind in [
        Implementation::Mutex,
        Implementation::Spin,
        Implementation::Std,
    ] {
        for threads in [0, 1, 2, 8, 16, 33] {
            let result = scenarios::mutex(kind, threads, 1000).unwrap();
            assert_eq!(result.total, threads as u64 * 1000);
            assert_eq!(result.total, result.expected);
            assert_eq!(result.max_inside, usize::from(threads != 0));
        }
    }
}

#[test]
fn try_lock_and_raii() {
    assert_eq!(scenarios::trylock().unwrap(), 13);
    let lock = Mutex::new(1);
    *lock.lock() += 1;
    assert_eq!(*lock.try_lock().unwrap(), 2);

    let rwlock = RwLock::new(1);
    *rwlock.write() += 1;
    assert_eq!(*rwlock.try_lock_read().unwrap(), 2);
}

#[test]
fn mutex_parks_and_wakes_a_waiter() {
    let lock = Mutex::new(0);
    thread::scope(|scope| {
        let held = lock.lock();
        let writer = scope.spawn(|| *lock.lock() = 42);

        let deadline = Instant::now() + Duration::from_secs(3);
        while lock.park_count() == 0 && Instant::now() < deadline {
            thread::yield_now();
        }
        let parked = lock.park_count();
        drop(held);
        writer.join().unwrap();

        assert!(parked > 0);
        assert_eq!(*lock.lock(), 42);
    });
}

#[test]
fn rwlock_keeps_state_consistent() {
    for (readers, writers) in [(0, 0), (0, 8), (8, 0), (12, 3)] {
        let result = scenarios::rwlock(readers, writers, 1000).unwrap();
        assert_eq!(result.reads, readers as u64 * 1000);
        assert_eq!(result.writes, writers as u64 * 1000);
        assert_eq!(result.writes, result.expected_writes);
        assert_eq!(result.max_writers, usize::from(writers != 0));
        assert_eq!(result.violations, 0);
    }
}

#[test]
fn rwlock_admits_multiple_readers_and_blocks_new_ones_for_a_writer() {
    let lock = RwLock::new(0);
    thread::scope(|scope| {
        let first = lock.read();
        let second = lock.try_lock_read().unwrap();
        let writer = scope.spawn(|| *lock.write() = 42);

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut blocked = false;
        while Instant::now() < deadline {
            if lock.try_lock_read().is_none() {
                blocked = true;
                break;
            }
            thread::yield_now();
        }

        drop(first);
        let blocked_with_one_reader = lock.try_lock_read().is_none();
        drop(second);
        writer.join().unwrap();

        assert!(blocked && blocked_with_one_reader);
        assert_eq!(*lock.read(), 42);
    });
    assert!(scenarios::rw_parallel(8, Duration::from_millis(15)).unwrap() > 1);
    let result = scenarios::rw_nostarve(8, Duration::from_millis(80)).unwrap();
    assert!(result.writer_acquisitions > 0);
}
