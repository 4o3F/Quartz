use quartz_protocol::selfreg::ExternalSourceRate;

pub(super) struct Bucket {
    rate: ExternalSourceRate,
    last: u64,
    credit: u128,
}
impl Bucket {
    pub(super) fn new(rate: ExternalSourceRate, now: u64) -> Self {
        let credit =
            u128::from(rate.max_requests.get()) * u128::from(rate.window_seconds.get()) * 1000;
        Self {
            rate,
            last: now,
            credit,
        }
    }
    pub(super) fn admits(&mut self, rate: &ExternalSourceRate, now: u64) -> bool {
        if &self.rate != rate {
            *self = Self::new(rate.clone(), now);
        }
        let cost = u128::from(rate.window_seconds.get()) * 1000;
        let capacity = u128::from(rate.max_requests.get()) * cost;
        let elapsed = now.saturating_sub(self.last);
        self.last = self.last.max(now);
        self.credit = self
            .credit
            .saturating_add(u128::from(elapsed) * u128::from(rate.max_requests.get()))
            .min(capacity);
        if self.credit < cost {
            return false;
        }
        self.credit -= cost;
        true
    }
}
