//! Critical-section guarded lock with RAII release for `freertos-rs`.
//!
//! Avoids `static mut` by encapsulating `UnsafeCell<T>` behind an atomic
//! lock with an RAII `Drop` guard.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

/// Spin-guarded critical-section cell for the global C-ABI kernel instance.
pub struct KernelLock<T> {
    locked: AtomicBool,
    inner: UnsafeCell<T>,
}

// SAFETY: Access to `inner` is serialized by `locked` acquire/release operations.
unsafe impl<T: Send> Sync for KernelLock<T> {}

impl<T> KernelLock<T> {
    /// Creates a new unlocked [`KernelLock`].
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            inner: UnsafeCell::new(value),
        }
    }

    /// Acquires the lock and returns an RAII guard that releases it on `Drop`.
    pub fn lock(&self) -> KernelLockGuard<'_, T> {
        let saved_irq = crate::port::irq_save();
        #[cfg(target_has_atomic = "8")]
        {
            while self
                .locked
                .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
            {
                core::hint::spin_loop();
            }
        }
        #[cfg(not(target_has_atomic = "8"))]
        {
            while self.locked.load(Ordering::Acquire) {
                core::hint::spin_loop();
            }
            self.locked.store(true, Ordering::Release);
        }
        KernelLockGuard {
            lock: self,
            saved_irq,
        }
    }
}

/// RAII guard for [`KernelLock`].
pub struct KernelLockGuard<'a, T> {
    lock: &'a KernelLock<T>,
    saved_irq: u32,
}

impl<T> Deref for KernelLockGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        // SAFETY: `KernelLockGuard` holds the exclusive lock.
        unsafe { &*self.lock.inner.get() }
    }
}

impl<T> DerefMut for KernelLockGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: `KernelLockGuard` holds the exclusive lock.
        unsafe { &mut *self.lock.inner.get() }
    }
}

impl<T> Drop for KernelLockGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
        crate::port::irq_restore(self.saved_irq);
    }
}
