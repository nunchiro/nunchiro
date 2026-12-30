//! The portrait of a bot on another Mac, for the window: over a connection that is up, and checked before it is shown.
use super::{SendError, control_path, send};
use crate::api::{Reply, Request, Response};
use std::{
    ffi::OsString,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn off<T>(alias: &str) -> Result<T, String> {
    Err(format!("machine {alias}: not connected"))
}

/// `slot`: the connection that is up, if any; the caller holds no lock, for the other Mac answers in its own time.
/// Never connects by itself and never adds `alias` to the list of Macs, as other requests do.
pub(super) fn fetch(
    home: &Path,
    alias: &str,
    slot: Option<usize>,
    request: Request,
    stopping: &AtomicBool,
) -> Response {
    let Some(slot) = slot else {
        return off(alias);
    };
    if stopping.load(Ordering::SeqCst) {
        return Err("core is stopping".into());
    }
    let master = control_path(home, slot)?;
    match send(home, alias, request, Some(&master))? {
        Reply::BotFacePng { png_b64 } if crate::team::face::is_clean_b64(&png_b64) => {
            Ok(Reply::BotFacePng { png_b64 })
        }
        _ => Err("portrait not found".into()),
    }
}

/// Refuses the ssh of a portrait that could connect by itself: its connection has no socket any more, or this is the
/// second try, alone. The arguments of one that only rides start with `-F none` (`channel::remote_argv_with_user`).
pub(super) fn only_rides(
    alias: &str,
    request: &Request,
    args: &[OsString],
) -> Result<(), SendError> {
    let rides = args.first().is_some_and(|arg| arg == "-F");
    if matches!(request, Request::BotFaceGet { .. }) && !rides {
        return off(alias).map_err(SendError::Local);
    }
    Ok(())
}
