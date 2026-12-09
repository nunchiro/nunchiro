//! Chunked owner portrait upload (`BotFaceUpload`), authenticated base64 read (`BotFaceGet`),
//! and off-lock request handling for bot portrait sidecars.
use super::*;
use crate::api::{Reply, Request, Response};
use std::time::SystemTime;

const UPLOAD_DIR: &str = ".face-upload";
const UPLOAD_PART: &str = ".part-";
const MAX_ACTIVE_UPLOADS: usize = 16;
const STALE_UPLOAD_AGE: Duration = Duration::from_secs(600);

/// One piece of a chunked owner portrait upload (`Request::BotFaceUpload`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct UploadPiece {
    pub id: String,
    pub upload: String,
    pub offset: u64,
    pub chunk_b64: String,
    pub last: bool,
    pub sha256: String,
}

/// Request parameters for reading a verified portrait PNG as base64 (`Request::BotFaceGet`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct GetQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    pub sha16: String,
}

struct TempFile(PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Reads a verified committed or staged portrait PNG as standard base64 for authenticated RPC.
pub fn get_png_b64(home: &Path, query: &GetQuery) -> Result<String, String> {
    let png = match (query.id.as_deref(), query.stage.as_deref()) {
        (Some(id), None) => read_png_checked(home, id, &query.sha16),
        (None, Some(stage)) => read_staged_png_checked(home, stage, &query.sha16),
        _ => return Err("portrait get takes either id or stage".into()),
    }
    .ok_or("portrait not found")?;
    Ok(crate::images::encode(&png))
}

fn upload_dir(home: &Path) -> PathBuf {
    home.join("team").join(UPLOAD_DIR)
}

/// Removes leftover chunked portrait upload part files at core start.
pub(crate) fn clean_uploads(home: &Path) {
    let Ok(entries) = fs::read_dir(upload_dir(home)) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(UPLOAD_PART) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn prune_and_cap_uploads(folder: &Path, part: &Path) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Ok(());
    };
    let now = SystemTime::now();
    let mut active = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_name().to_string_lossy().starts_with(UPLOAD_PART) {
            continue;
        }
        let stale = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age > STALE_UPLOAD_AGE);
        if stale && path != part {
            let _ = fs::remove_file(path);
        } else if path != part {
            active += 1;
        }
    }
    if active >= MAX_ACTIVE_UPLOADS {
        return Err("too many portrait uploads in progress".into());
    }
    Ok(())
}

/// Appends one chunk of a <= 10 MiB portrait upload; on `last`, verifies SHA-256, runs sandboxed
/// `sips`, and commits `team/<id>/face.{png,json}`. Runs off the registry lock.
pub fn upload_piece(
    home: &Path,
    piece: &UploadPiece,
    at: u64,
) -> Result<(u64, Option<FaceSidecar>), String> {
    ensure_bot_exists(home, &piece.id)?;
    if !store::valid_id(&piece.upload) || piece.upload.len() < 8 {
        return Err("invalid portrait upload id".into());
    }
    if !is_hex(&piece.sha256, 64) {
        return Err("portrait sha256 must be 64 lowercase hex digits".into());
    }
    if piece.chunk_b64.len() > crate::images::MAX_PIECE_B64 {
        return Err("portrait upload piece exceeds 256 KiB of base64".into());
    }
    let bytes = crate::images::decode(&piece.chunk_b64)?;
    let folder = upload_dir(home);
    let part = folder.join(format!("{UPLOAD_PART}{}", piece.upload));
    let refuse = |e: String| -> Result<(u64, Option<FaceSidecar>), String> {
        let _ = fs::remove_file(&part);
        Err(e)
    };
    if piece.offset == 0
        && (bytes.len() >= 12 || piece.last)
        && let Err(e) = detect_format(&bytes)
    {
        return refuse(e);
    }
    let Some(received) = piece
        .offset
        .checked_add(bytes.len() as u64)
        .filter(|end| *end <= MAX_INPUT_BYTES)
    else {
        return refuse("portrait file exceeds 10 MiB".into());
    };
    store::private_dir(&folder)?;
    if piece.offset == 0 {
        prune_and_cap_uploads(&folder, &part)?;
    }
    let mut file = match OpenOptions::new()
        .append(true)
        .create(piece.offset == 0)
        .truncate(false)
        .mode(0o600)
        .open(&part)
    {
        Ok(f) => f,
        Err(_) => return refuse("portrait upload offset does not follow the last piece".into()),
    };
    if piece.offset == 0 {
        file.set_len(0).map_err(|e| e.to_string())?;
    }
    let have = file.metadata().map_err(|e| e.to_string())?.len();
    if have != piece.offset {
        return refuse("portrait upload offset does not follow the last piece".into());
    }
    if let Err(e) = file.write_all(&bytes) {
        return refuse(e.to_string());
    }
    drop(file);
    if !piece.last {
        return Ok((received, None));
    }
    finish_upload(home, &piece.id, part, &piece.sha256, received, at)
}

fn finish_upload(
    home: &Path,
    bot_id: &str,
    part: PathBuf,
    expected_sha256: &str,
    received: u64,
    at: u64,
) -> Result<(u64, Option<FaceSidecar>), String> {
    let _cleanup = TempFile(part.clone());
    let f = fs::File::open(&part).map_err(|_| "portrait upload file is gone".to_string())?;
    let mut raw = Vec::new();
    f.take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|_| "portrait upload file could not be read".to_string())?;
    if raw.len() as u64 > MAX_INPUT_BYTES {
        return Err("portrait file exceeds 10 MiB".into());
    }
    if sha256_hex(&raw) != expected_sha256 {
        return Err("portrait upload sha256 does not match the bytes received".into());
    }
    let (png, sha) = sanitize_bytes(home, &raw)?;
    let sidecar = set_image(home, bot_id, &png, &sha, FaceSource::Upload, at)?;
    Ok((received, Some(sidecar)))
}

/// Runs portrait requests that need no registry lock (`BotFaceSet`, `BotFaceClear`,
/// `BotFaceUpload`, `BotFaceGet`).
pub(crate) fn handle_request(home: &Path, request: Request) -> Response {
    match request {
        Request::BotFaceSet {
            id,
            file,
            image_b64,
            accent,
            extra,
        } => {
            let sidecar = owner_set(
                home,
                &id,
                file.as_deref(),
                image_b64.as_deref(),
                accent.as_deref(),
                extra.as_deref(),
                crate::queue::now_ms(),
            )?;
            Ok(Reply::BotFace {
                id,
                sidecar: Some(sidecar),
            })
        }
        Request::BotFaceClear { id } => {
            clear(home, &id)?;
            Ok(Reply::BotFace { id, sidecar: None })
        }
        Request::BotFaceUpload {
            id,
            upload,
            offset,
            chunk_b64,
            last,
            sha256,
        } => {
            let piece = UploadPiece {
                id: id.clone(),
                upload,
                offset,
                chunk_b64,
                last,
                sha256,
            };
            let (received, sidecar) = upload_piece(home, &piece, crate::queue::now_ms())?;
            Ok(Reply::BotFaceUpload {
                id,
                received,
                sidecar,
            })
        }
        Request::BotFaceGet { id, stage, sha16 } => Ok(Reply::BotFacePng {
            png_b64: get_png_b64(home, &GetQuery { id, stage, sha16 })?,
        }),
        _ => Err("not a bot portrait request".into()),
    }
}
