use crate::link::TopicChange;

pub(super) enum SelfregRefresh {
    Idle,
    Ready { change: TopicChange, rearm: bool },
    InFlight { rearm: bool },
}
impl SelfregRefresh {
    pub(super) fn request(&mut self) {
        match self {
            Self::Idle => {
                *self = Self::Ready {
                    change: TopicChange::Unsubscribe,
                    rearm: false,
                };
            }
            Self::Ready { rearm, .. } | Self::InFlight { rearm } => *rearm = true,
        }
    }
    pub(super) fn start(&mut self) -> Option<TopicChange> {
        let Self::Ready { change, rearm } = *self else {
            return None;
        };
        *self = Self::InFlight { rearm };
        Some(change)
    }
    pub(super) fn finish(&mut self, change: TopicChange) {
        let Self::InFlight { rearm } = *self else {
            return;
        };
        *self = match change {
            TopicChange::Unsubscribe => Self::Ready {
                change: TopicChange::Subscribe,
                rearm,
            },
            TopicChange::Subscribe if rearm => Self::Ready {
                change: TopicChange::Unsubscribe,
                rearm: false,
            },
            TopicChange::Subscribe => Self::Idle,
        };
    }
}
