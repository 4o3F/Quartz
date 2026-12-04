use quartz_data::store::Store;
use std::time::Duration;

pub(crate) struct WriteWaitGuard<'store> {
    store: &'store mut Store,
    previous_limit: Duration,
}

impl<'store> WriteWaitGuard<'store> {
    pub(crate) fn new(store: &'store mut Store, remaining: Duration) -> Self {
        let previous_limit = store.limit_write_wait(remaining);
        Self {
            store,
            previous_limit,
        }
    }

    pub(crate) fn store(&mut self) -> &mut Store {
        self.store
    }
}

impl Drop for WriteWaitGuard<'_> {
    fn drop(&mut self) {
        self.store.limit_write_wait(self.previous_limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_guards_restore_each_previous_limit() {
        let directory = tempfile::tempdir().expect("temporary data directory");
        let mut store =
            Store::open(&quartz_data::DataDirectory::new(directory.path())).expect("open store");
        for original in [Duration::MAX, Duration::from_millis(1500)] {
            store.limit_write_wait(original);
            let outer_limit = Duration::from_millis(100);
            let inner_limit = Duration::from_millis(10);
            {
                let mut outer = WriteWaitGuard::new(&mut store, outer_limit);
                assert_eq!(outer.store().limit_write_wait(outer_limit), outer_limit);
                {
                    let mut inner = WriteWaitGuard::new(outer.store(), inner_limit);
                    assert_eq!(inner.store().limit_write_wait(inner_limit), inner_limit);
                }
                assert_eq!(outer.store().limit_write_wait(outer_limit), outer_limit);
            }
            assert_eq!(store.limit_write_wait(original), original);
        }
    }
}
