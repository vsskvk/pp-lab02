use std::cell::{Cell, UnsafeCell};
use std::hint::spin_loop;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static SEED: AtomicU32 = AtomicU32::new(1);

thread_local! {
    static RANDOM: Cell<u32> = Cell::new(SEED.fetch_add(0x9e37_79b9, Ordering::Relaxed).max(1));
}

pub struct SpinLock<T> {
    held: AtomicBool,
    value: UnsafeCell<T>,
}

pub struct SpinGuard<'a, T> {
    lock: &'a SpinLock<T>,
    marker: PhantomData<&'a mut T>,
}

// SAFETY: успешный атомарный захват создаёт ровно один guard и даёт ему
// эксклюзивный доступ к T. Release при освобождении публикует изменения.
unsafe impl<T: Send> Sync for SpinLock<T> {}

impl<T> SpinLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            held: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> SpinGuard<'_, T> {
        if self.held.swap(true, Ordering::Acquire) {
            self.lock_slow();
        }
        self.guard()
    }

    #[cold]
    fn lock_slow(&self) {
        let mut delay = 1;
        loop {
            while self.held.load(Ordering::Relaxed) {
                spin_loop();
            }

            let random = RANDOM.with(|state| {
                let mut value = state.get();
                value ^= value << 13;
                value ^= value >> 17;
                value ^= value << 5;
                state.set(value);
                value
            });
            for _ in 0..delay + (random & (delay - 1)) {
                spin_loop();
            }
            if !self.held.load(Ordering::Relaxed) && !self.held.swap(true, Ordering::Acquire) {
                return;
            }
            delay = (delay * 2).min(64);
        }
    }

    pub fn try_lock(&self) -> Option<SpinGuard<'_, T>> {
        self.held
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| self.guard())
    }

    fn guard(&self) -> SpinGuard<'_, T> {
        SpinGuard {
            lock: self,
            marker: PhantomData,
        }
    }
}

impl<T> Deref for SpinGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: guard удерживает блокировку, пока живёт ссылка.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for SpinGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: существует один guard, а его изменяемое заимствование уникально.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for SpinGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.held.store(false, Ordering::Release);
    }
}
