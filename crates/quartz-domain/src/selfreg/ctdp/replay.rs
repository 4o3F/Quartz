//! 按记录顺序从空状态重建 CTDP 投影。

use super::{Error, Event, State, apply_mut};
use std::borrow::Borrow;

/// 接受拥有的事件或事件引用，按输入顺序回放。
///
/// # Errors
/// 返回首条不能应用的事件所产生的错误。
pub fn replay<I>(events: I) -> Result<State, Error>
where
    I: IntoIterator,
    I::Item: Borrow<Event>,
{
    events
        .into_iter()
        .try_fold(State::default(), |mut state, event| {
            apply_mut(&mut state, event.borrow())?;
            Ok(state)
        })
}
