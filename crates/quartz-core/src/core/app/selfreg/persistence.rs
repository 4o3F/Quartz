//! Atomic persistence of decided state changes and receipts.
use super::{Change, Error, Receipt, Snapshot, toast};
use quartz_data::{
    rules::{registry::ExecutedRules, selfreg::PreparedPrecedent},
    store::selfreg as storage,
};
use quartz_domain::{capture::UtcInstant, selfreg::common};

pub(super) struct Committed<'registry> {
    pub(super) candidate: Snapshot,
    pub(super) rules: Option<ExecutedRules<'registry>>,
    pub(super) reset_notices: Vec<toast::ResetNotice>,
}

impl Change {
    pub(super) fn persist<'registry>(
        mut self,
        connection: &mut storage::SelfregTx<'_>,
        prepared: Option<PreparedPrecedent<'registry>>,
        context: &common::Context,
    ) -> Result<(Receipt, Option<Committed<'registry>>), Error> {
        if !self.events.is_empty() {
            connection.save_objects(
                &self.candidate.ctdp,
                &self.candidate.rsip,
                context.at,
                &self.excluded,
            )?;
        }
        connection.insert_request(
            &self.receipt.request_uuid,
            &self.hash,
            context.at,
            self.external_source,
        )?;
        let rules = prepared
            .map(|prepared| {
                let at = UtcInstant::try_from(context.at.get())
                    .map_err(|source| Error::Clock { source })?;
                prepared
                    .execute(&mut connection.rules(), at)
                    .map_err(|source| Error::ExecuteRule { source })
            })
            .transpose()?;
        // insert_event resolves object and suspect-event references after object writes
        // and earlier event inserts in this transaction.
        // SQLite assigns event ids during insertion; only then can the receipt be finalized.
        self.receipt.event_ids = self
            .events
            .iter()
            .enumerate()
            .map(|(index, event)| connection.insert_event(event, index, self.external_source))
            .collect::<Result<_, _>>()?;
        self.candidate.last_event_id = self
            .receipt
            .event_ids
            .last()
            .copied()
            .unwrap_or(self.candidate.last_event_id);
        self.receipt.state_version = self.candidate.last_event_id;
        connection.save_receipt(&self.receipt.request_uuid, &self.receipt)?;
        if let Some(verified) = &self.external {
            verified
                .touch(connection)
                .map_err(|source| Error::External { source })?;
        }
        if !self.publish {
            return Ok((self.receipt, None));
        }
        Ok((
            self.receipt,
            Some(Committed {
                candidate: self.candidate,
                rules,
                reset_notices: self.reset_notices,
            }),
        ))
    }
}
