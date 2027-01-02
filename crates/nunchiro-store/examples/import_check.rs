//! Imports a private copy of a home into a new database, compares both and prints the counts. Never give it a home that a
//! core uses: a change during the import is no fault of the import.
//!
//! cargo run -p nunchiro-store --example import_check -- COPY_OF_THE_HOME USER_HOME NEW_DATABASE [PROJECT_PATH...]
use nunchiro_store::OldFiles;
use std::{path::Path, time::Instant};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (Some(home), Some(user), Some(to)) = (args.next(), args.next(), args.next()) else {
        return Err("give: copy of the home, home folder of the user, new database".into());
    };
    let from = OldFiles {
        home: home.into(),
        user,
        projects: args.collect(),
        // Only the app knows secrets. This database is for a comparison on a private copy.
        mask: |text| text.into(),
    };
    let start = Instant::now();
    for (what, n) in from.import(Path::new(&to), "import-check")? {
        println!("{n:>9} {what}");
    }
    println!("equal to the files, {:?}", start.elapsed());
    Ok(())
}
