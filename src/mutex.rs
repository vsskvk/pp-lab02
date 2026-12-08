use std::cell::UnsafeCell;
use std::collections::VecDeque;
use std::hint::spin_loop;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use crate::{Waiter, spin::SpinLock};

const FREE: u8 = 0;
const LOCKED: u8 = 1;
const WAITING: u8 = 2;

pub struct Mutex<T> {
    state: AtomicU8,
    waiters: SpinLock<VecDeque<Arc<Waiter>>>,
    parks: AtomicU64,
    value: UnsafeCell<T>,
}

pub struct MutexGuard<'a, T> {
    lock: &'a Mutex<T>,
    marker: PhantomData<&'a mut T>,
}

// SAFETY: только поток, сменивший FREE на занятое состояние, получает guard.
// Acquire при захвате согласован с Release предыдущего освобождения.
unsafe impl<T: Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self {
            state: AtomicU8::new(FREE),
            waiters: SpinLock::new(VecDeque::new()),
            parks: AtomicU64::new(0),
            value: UnsafeCell::new(value),
        }
    }

    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        self.state
            .compare_exchange(FREE, LOCKED, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| MutexGuard {
                lock: self,
                marker: PhantomData,
            })
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        self.try_lock().unwrap_or_else(|| self.lock_slow())
    }

    #[cold]
    fn lock_slow(&self) -> MutexGuard<'_, T> {
        for _ in 0..40 {
            if self.state.load(Ordering::Relaxed) == FREE {
                if let Some(guard) = self.try_lock() {
                    return guard;
                }
            }
            spin_loop();
        }

        let waiter = Arc::new(Waiter::new());
        loop {
            {
                let mut queue = self.waiters.lock();
                // unlock видит WAITING после постановки в очередь либо уже
                // отпустил мьютекс, и тогда обмен захватывает свободный мьютекс.
                queue.push_back(Arc::clone(&waiter));
                if self.state.swap(WAITING, Ordering::Acquire) == FREE {
                    queue.pop_back();
                    if queue.is_empty() {
                        self.state.store(LOCKED, Ordering::Relaxed);
                    }
                    return MutexGuard {
                        lock: self,
                        marker: PhantomData,
                    };
                }
            }
            waiter.wait(|| {
                self.parks.fetch_add(1, Ordering::Relaxed);
            });
        }
    }

    pub fn park_count(&self) -> u64 {
        self.parks.load(Ordering::Relaxed)
    }

    fn unlock(&self) {
        if self.state.swap(FREE, Ordering::Release) == WAITING {
            let next = self.waiters.lock().pop_front();
            if let Some(waiter) = next {
                waiter.wake();
            }
        }
    }
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: guard удерживает мьютекс на протяжении заимствования.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: существует один guard, а его изменяемое заимствование уникально.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.unlock();
    }
}
