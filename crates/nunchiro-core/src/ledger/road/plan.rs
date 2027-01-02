//! Where the plan of a project stands: in its two files, or in the task database when the home has one.
use super::{Road, decode, encode, file, load, read, save, storage};
use crate::database;
use nunchiro_store::Store;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) struct Plan {
    pub path: PathBuf,
    project: String,
    db: Option<Arc<Store>>,
}
type Read = (Vec<u8>, Road);

impl Plan {
    pub fn of(home: &Path, place: &Path) -> Result<Self, String> {
        Ok(Self {
            path: file(home, place),
            project: place.to_string_lossy().into(),
            db: database::of(home)?,
        })
    }
    fn stored(&self, db: &Store, previous: bool) -> Result<Option<Read>, String> {
        let text = database::save::plan(db, &self.project, previous)?;
        text.map(|text| decode(text.as_bytes()).map(|road| (text.into_bytes(), road)))
            .transpose()
    }
    pub fn there(&self) -> Result<bool, String> {
        let Some(db) = &self.db else {
            let previous = self.path.with_extension("previous.json");
            return Ok(read(&self.path)?.is_some() || read(&previous)?.is_some());
        };
        let plan = |previous| database::save::plan(db, &self.project, previous);
        Ok(plan(false)?.is_some() || plan(true)?.is_some())
    }
    /// As with the files: a plan before that cannot be read, or that stands alone, stops each change.
    pub fn load(&self) -> Result<Option<Read>, String> {
        let Some(db) = &self.db else {
            return load(&self.path);
        };
        match (self.stored(db, false)?, self.stored(db, true)?) {
            (None, Some(_)) => Err("road missing, retry for automatic recovery".into()),
            (plan, _) => Ok(plan),
        }
    }
    pub fn in_files(&self) -> bool {
        self.db.is_none()
    }
    /// Without a repair.
    pub fn inspect(&self) -> Result<Option<Road>, String> {
        match &self.db {
            Some(_) => Ok(self.load()?.map(|(_, road)| road)),
            None => storage::inspect_read_only(&self.path),
        }
    }
    /// A lost plan comes back from the one before it.
    pub fn open(&self, warnings: &mut Vec<String>) -> Result<Option<Read>, String> {
        let Some(db) = &self.db else {
            return storage::open(&self.path, warnings);
        };
        let (plan, before) = (self.stored(db, false)?, self.stored(db, true)?);
        let (None, Some((_, mut road))) = (&plan, before) else {
            return Ok(plan);
        };
        storage::recovered(&mut road);
        let bytes = encode(&road)?;
        self.put(db, [(false, bytes.as_slice())])?;
        warnings.push(storage::RESTORED.into());
        Ok(Some((bytes, road)))
    }
    /// `old`: what the caller read.
    pub fn is(&self, old: Option<&[u8]>) -> Result<bool, String> {
        Ok(self.load()?.as_ref().map(|(bytes, _)| bytes.as_slice()) == old)
    }
    pub fn save(&self, old: Option<&[u8]>, road: &Road) -> Result<(), String> {
        let Some(db) = &self.db else {
            return save(&self.path, old, road);
        };
        let bytes = encode(road)?;
        if !self.is(old)? {
            return Err("road changed, read it again".into());
        }
        let before = old.unwrap_or(&bytes);
        self.put(db, [(true, before), (false, bytes.as_slice())])
    }
    fn put<'a>(
        &self,
        db: &Store,
        plans: impl IntoIterator<Item = (bool, &'a [u8])>,
    ) -> Result<(), String> {
        let text = |bytes: &[u8]| String::from_utf8(bytes.into()).map_err(|e| e.to_string());
        let key = |previous| (self.project.clone(), previous);
        let plans = plans
            .into_iter()
            .map(|(of, bytes)| Ok((key(of), Some(text(bytes)?))));
        let plans = plans.collect::<Result<Vec<_>, String>>()?;
        database::save::edit(db, |e| e.plans.extend(plans))
    }
    /// The folder of the files, before a task is made for an idea: later it could not be undone.
    pub fn ready(&self) -> Result<(), String> {
        match (&self.db, self.path.parent()) {
            (None, Some(folder)) => crate::store::private_dir(folder),
            _ => Ok(()),
        }
    }
}

/// A plan that a moved project replaces, as a file beside the old ones.
pub(in crate::ledger) fn keep_aside(home: &Path, place: &Path, text: &str) -> Result<(), String> {
    let id = crate::store::new_id()?;
    let path = file(home, place).with_extension(format!("json.v1.{id}.aside"));
    crate::store::private_dir(&home.join("roads"))?;
    crate::store::write_new(&path, text.as_bytes(), None)
}
