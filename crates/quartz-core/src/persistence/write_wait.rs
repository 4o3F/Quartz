use quartz_data::store::Store;
use std::time::Duration;

pub(crate) struct WriteWaitGuard<'store> {
    store: &'store mut Store,
}

impl<'store> WriteWaitGuard<'store> {
    pub(crate) fn new(store: &'store mut Store, remaining: Duration) -> Self {
        store.limit_write_wait(remaining);
        Self { store }
    }

    pub(crate) fn store(&mut self) -> &mut Store {
        self.store
    }
}

impl Drop for WriteWaitGuard<'_> {
    fn drop(&mut self) {
        self.store.limit_write_wait(Duration::MAX);
    }
}
