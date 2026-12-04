//! Committed capture and availability evidence.
use super::Error;
use diesel::{
    ExpressionMethods, NullableExpressionMethods, OptionalExtension, QueryDsl, RunQueryDsl,
    SqliteConnection,
};

pub(crate) fn availability_evidence(
    connection: &mut SqliteConnection,
    run: quartz_domain::capture::RunId,
    first: u64,
    last: u64,
) -> Result<Option<quartz_domain::selfreg::signal::Evidence>, Error> {
    use crate::store::schema::availability_intervals as rows;
    use quartz_domain::selfreg::signal::{Evidence, FactId};
    let run = i64::try_from(run.get()).map_err(|_| Error::InvalidRecord)?;
    let first = FactId::try_from(first).map_err(|_| Error::InvalidRecord)?;
    let last = FactId::try_from(last).map_err(|_| Error::InvalidRecord)?;
    let mut exists = |id: FactId| -> Result<bool, Error> {
        Ok(rows::table
            .filter(rows::run_id.eq(run))
            .filter(rows::id.eq(id.get()))
            .select(rows::id.assume_not_null())
            .first::<i64>(connection)
            .optional()?
            .is_some())
    };
    Ok(
        if first.get() > 0 && first <= last && exists(first)? && exists(last)? {
            Some(Evidence::AvailabilityRange { first, last })
        } else {
            None
        },
    )
}

pub(crate) fn capture_evidence(
    connection: &mut SqliteConnection,
    run: quartz_domain::capture::RunId,
    first: quartz_domain::capture::RowId,
    last: quartz_domain::capture::RowId,
) -> Result<Option<quartz_domain::selfreg::signal::Evidence>, Error> {
    use crate::store::schema::intervals;
    use quartz_domain::selfreg::signal::{Evidence, FactId};
    let run = i64::try_from(run.get()).map_err(|_| Error::InvalidRecord)?;
    let mut resolve = |sequence: u64| -> Result<Option<FactId>, Error> {
        let sequence = i64::try_from(sequence).map_err(|_| Error::InvalidRecord)?;
        let id = intervals::table
            .filter(intervals::run_id.eq(run))
            .filter(intervals::sequence.eq(sequence))
            .select(intervals::id.assume_not_null())
            .first::<i64>(connection)
            .optional()?;
        id.map(|id| {
            if id < 0 {
                return Err(Error::InvalidRecord);
            }
            Ok(FactId::new(id))
        })
        .transpose()
    };
    if first.get() == 0 || first > last {
        return Err(Error::InvalidRecord);
    }
    Ok(match (resolve(first.get())?, resolve(last.get())?) {
        (Some(first), Some(last)) if first <= last => Some(Evidence::FactRange { first, last }),
        _ => None,
    })
}
