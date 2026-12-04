//! Distinct generation counters for rejecting stale asynchronous responses.

macro_rules! define_generation {
    ($(#[$meta:meta])* $vis:vis struct $name:ident;) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
        $vis struct $name(u64);

        impl $name {
            /// Returns the next monotonic generation.
            #[must_use]
            $vis const fn next(self) -> Self {
                Self(self.0.saturating_add(1))
            }

            /// Returns whether `incoming` matches the active generation.
            #[must_use]
            $vis const fn accepts(self, incoming: Self) -> bool {
                self.0 == incoming.0
            }
        }
    };
}

pub(super) use define_generation;
