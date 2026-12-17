//! Poison-safe std sync primitives (BE-R8). Poisoning from a panicking holder
//! must not turn every later lock acquisition into a panic on request paths.

use std::sync::{Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[allow(dead_code)]
pub fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

#[allow(dead_code)]
pub fn write<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn shared_sync_lock_survives_poison() {
        let mutex = Arc::new(Mutex::new(7_u32));
        let holder = mutex.clone();
        let panicked = std::thread::spawn(move || {
            let _guard = crate::shared::sync::lock(&holder);
            panic!("poison the mutex");
        })
        .join();
        assert!(panicked.is_err());
        assert!(mutex.is_poisoned());
        {
            let mut guard = lock(&mutex);
            *guard += 1;
        }
        assert_eq!(*lock(&mutex), 8);

        let lock_value = RwLock::new(1_u32);
        let rw = &lock_value;
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = rw.write().unwrap();
            panic!("poison the rwlock");
        }));
        assert!(poisoned.is_err());
        {
            let mut guard = write(&lock_value);
            *guard = 2;
        }
        assert_eq!(*read(&lock_value), 2);
    }
}
