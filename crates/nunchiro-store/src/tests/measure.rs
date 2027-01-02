//! By hand or weekly: they need minutes, or a disk image.
use super::*;
use std::{process::Command, time::Instant};

fn hdiutil(args: &[&str]) {
    let done = Command::new("hdiutil").args(args).output().unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
}
fn free(at: &Path) -> u64 {
    let df = Command::new("df").arg("-k").arg(at).output().unwrap();
    let said = String::from_utf8(df.stdout).unwrap();
    let mut row = said.lines().last().unwrap().split_whitespace();
    row.nth(3).unwrap().parse::<u64>().unwrap() * 1024
}
struct Disk(PathBuf);
impl Drop for Disk {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil")
            .args(["detach", "-force"])
            .arg(&self.0)
            .output();
    }
}

#[test]
fn a_really_full_disk_loses_nothing_and_saving_goes_on_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let (image, at) = (dir.path().join("small.dmg"), dir.path().join("disk"));
    let (image, mount) = (image.to_str().unwrap(), at.to_str().unwrap());
    hdiutil(&[
        "create", "-size", "12m", "-fs", "HFS+", "-volname", "small", image,
    ]);
    hdiutil(&["attach", "-nobrowse", "-mountpoint", mount, image]);
    let _disk = Disk(at.clone());
    let (store, path) = fresh(&at);
    let filler = at.join("filler");
    let mut refused = 0;
    for round in 0..3 {
        fs::write(&filler, vec![0; 3 << 20]).unwrap();
        for i in 0..400 {
            let before = store.read();
            let (key, text) = (format!("{round}-{i}"), "y".repeat(20_000));
            let said = put(&store, &key, &text);
            let unclear = matches!(said, Err(SaveError::Unclear(_)));
            match said {
                Ok(_) => continue,
                Err(SaveError::NotSaved(e) | SaveError::Unclear(e)) => {
                    // 13 is "full"; and the disk itself says it.
                    assert!(e.ends_with("SQLite error 13"), "{e}");
                    assert!(free(&at) < 1 << 20, "{} bytes free", free(&at));
                    refused += 1;
                }
                Err(e) => panic!("{e:?}"),
            }
            assert_eq!(store.read(), before);
            let found = after_a_stop(&path, dir.path());
            // "Unclear" allows the whole new save too.
            let new = found.saves == before.saves + 1 && body(&found, &key) == Some(text);
            assert!(found == before || unclear && new);
            break;
        }
        fs::remove_file(&filler).unwrap();
        put(&store, "room", &round.to_string()).unwrap();
    }
    assert_eq!(refused, 3);
}

#[test]
fn twenty_thousand_saves_without_a_pause() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    let (mut times, mut largest, mut tidied) = (vec![], 0, Instant::now());
    std::thread::scope(|s| {
        let (stop, stopped) = mpsc::channel::<()>();
        let (store, path) = (&store, &path);
        s.spawn(move || {
            while stopped
                .recv_timeout(Duration::from_secs(1))
                .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout)
            {
                store.tidy().unwrap();
            }
        });
        for i in 0..20_000 {
            let start = Instant::now();
            put(
                store,
                &format!("t{}", i % 300),
                &format!("{i} {}", "z".repeat(2_000)),
            )
            .unwrap();
            times.push(start.elapsed());
            largest = largest.max(fs::metadata(schema::beside(path, "-wal")).unwrap().len());
        }
        drop(stop);
        tidied = Instant::now();
    });
    times.sort();
    let ms = |at: usize| times[at].as_secs_f64() * 1000.0;
    println!(
        "save ms: median {:.1}, p95 {:.1}, worst {:.1}; over 50 ms: {}; largest log {} KiB; database {} KiB; end {:?}",
        ms(10_000),
        ms(19_000),
        ms(19_999),
        times.iter().filter(|t| t.as_millis() > 50).count(),
        largest >> 10,
        fs::metadata(&path).unwrap().len() >> 10,
        tidied.elapsed()
    );
    assert!(largest <= 64 << 20);
}
