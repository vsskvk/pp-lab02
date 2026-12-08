use std::cell::UnsafeCell;
use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::{Waiter, spin::SpinLock};

const WRITING: u32 = 1 << 31;
const PENDING: u32 = 1 << 30;
const MAX_READERS: u32 = PENDING - 1;

pub struct RwLock<T> {
    state: AtomicU32,
    waiters: SpinLock<Queues>,
    value: UnsafeCell<T>,
}

struct Queues {
    writers: VecDeque<Arc<Waiter>>,
    readers: VecDeque<Arc<Waiter>>,
}

pub struct ReadGuard<'a, T> {
    lock: &'a RwLock<T>,
}

pub struct WriteGuard<'a, T> {
    lock: &'a RwLock<T>,
}

// SAFETY: состояние разрешает либо совместные ссылки нескольких читателей,
// либо эксклюзивный доступ одного писателя. Acquire/Release упорядочивают доступ к T.
unsafe impl<T: Send + Sync> Sync for RwLock<T> {}

impl<T> RwLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            state: AtomicU32::new(0),
            waiters: SpinLock::new(Queues {
                writers: VecDeque::new(),
                readers: VecDeque::new(),
            }),
            value: UnsafeCell::new(value),
        }
    }

    pub fn try_lock_read(&self) -> Option<ReadGuard<'_, T>> {
        let mut state = self.state.load(Ordering::Relaxed);
        while state < PENDING {
            assert!(state < MAX_READERS, "слишком много активных читателей");
            match self.state.compare_exchange_weak(
                state,
                state + 1,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(ReadGuard { lock: self }),
                Err(actual) => state = actual,
            }
        }
        None
    }

    pub fn read(&self) -> ReadGuard<'_, T> {
        self.try_lock_read().unwrap_or_else(|| self.read_slow())
    }

    #[cold]
    fn read_slow(&self) -> ReadGuard<'_, T> {
        let waiter = Arc::new(Waiter::new());
        loop {
            {
                let mut queues = self.waiters.lock();
                queues.readers.push_back(Arc::clone(&waiter));
                if let Some(guard) = self.try_lock_read() {
                    queues.readers.pop_back();
                    return guard;
                }
            }
            waiter.wait(|| {});
        }
    }

    pub fn try_lock_write(&self) -> Option<WriteGuard<'_, T>> {
        self.state
            .compare_exchange(0, WRITING, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| WriteGuard { lock: self })
    }

    pub fn write(&self) -> WriteGuard<'_, T> {
        self.try_lock_write().unwrap_or_else(|| self.write_slow())
    }

    #[cold]
    fn write_slow(&self) -> WriteGuard<'_, T> {
        let waiter = Arc::new(Waiter::new());
        {
            let mut queues = self.waiters.lock();
            self.state.fetch_or(PENDING, Ordering::Relaxed);
            queues.writers.push_back(Arc::clone(&waiter));
            self.grant_writer(&mut queues);
        }
        waiter.wait(|| {});
        WriteGuard { lock: self }
    }

    fn unlock_read(&self) {
        if self.state.fetch_sub(1, Ordering::Release) == (PENDING | 1) {
            let mut queues = self.waiters.lock();
            self.grant_writer(&mut queues);
        }
    }

    fn unlock_write(&self) {
        let mut queues = self.waiters.lock();
        if queues.writers.is_empty() {
            self.state.store(0, Ordering::Release);
            for reader in queues.readers.drain(..) {
                reader.wake();
            }
        } else {
            self.state.store(PENDING, Ordering::Release);
            self.grant_writer(&mut queues);
        }
    }

    fn grant_writer(&self, queues: &mut Queues) {
        if self.state.load(Ordering::Acquire) == PENDING {
            let writer = queues.writers.pop_front().expect("ожидался писатель");
            let state = if queues.writers.is_empty() {
                WRITING
            } else {
                WRITING | PENDING
            };
            // Передача владения через ready. PENDING исключает быстрый захват
            // до смены состояния на WRITING.
            self.state.store(state, Ordering::Relaxed);
            writer.wake();
        }
    }
}

impl<T> Deref for ReadGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: счётчик учитывает этот guard и исключает любого писателя.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> Drop for ReadGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.unlock_read();
    }
}

impl<T> Deref for WriteGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: guard удерживает единственную писательскую блокировку.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for WriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: других читателей и писателей нет, guard заимствован уникально.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for WriteGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.unlock_write();
    }
}
