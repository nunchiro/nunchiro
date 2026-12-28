//! The kept size and place of the app window: what is kept, and where it opens on the displays connected now.
use crate::window_place::{Kept, MIN, Rect, fit, load, next, save};

const fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}
const MAIN: Rect = r(0.0, 25.0, 1512.0, 950.0);
/// A larger display to the left of the main one, a little higher.
const SIDE: Rect = r(-2560.0, -200.0, 2560.0, 1440.0);

#[test]
fn window_place_opens_where_it_was() {
    let own = r(200.0, 120.0, 1000.0, 700.0);
    assert_eq!(fit(own, &[MAIN], MAIN), own);
    let beside = r(-2400.0, -100.0, 1800.0, 1200.0);
    assert_eq!(fit(beside, &[MAIN, SIDE], MAIN), beside);
    // A little over the edge, and the title bar on two displays: the user put it there.
    let over = r(700.0, 120.0, 1000.0, 700.0);
    assert_eq!(fit(over, &[MAIN], MAIN), over);
    let across = r(-500.0, 100.0, 1000.0, 700.0);
    assert_eq!(fit(across, &[MAIN, SIDE], MAIN), across);
}

#[test]
fn window_place_without_its_display_opens_in_the_middle_of_the_main_one() {
    let gone = r(-2400.0, -100.0, 1000.0, 700.0);
    let middle = r(256.0, 150.0, 1000.0, 700.0);
    assert_eq!(fit(gone, &[MAIN], MAIN), middle);
    // Most of the title bar outside: to the right, above, and below.
    for (x, y) in [(1100.0, 120.0), (200.0, -40.0), (200.0, 970.0)] {
        assert_eq!(
            fit(r(x, y, 1000.0, 700.0), &[MAIN], MAIN),
            middle,
            "{x} {y}"
        );
    }
    // Too large for the main display as well.
    assert_eq!(fit(r(-2400.0, -100.0, 2400.0, 1300.0), &[MAIN], MAIN), MAIN);
}

#[test]
fn window_place_fits_the_display_and_never_goes_under_the_smallest_size() {
    assert_eq!(
        fit(r(0.0, 25.0, 2400.0, 700.0), &[MAIN], MAIN),
        r(0.0, 25.0, 1512.0, 700.0)
    );
    assert_eq!(
        fit(r(100.0, 60.0, 1000.0, 1300.0), &[MAIN], MAIN),
        r(100.0, 25.0, 1000.0, 950.0)
    );
    let small = fit(r(100.0, 60.0, 10.0, 0.0), &[MAIN], MAIN);
    assert_eq!((small.w, small.h), MIN);
    // No display is known: the main one.
    assert_eq!(
        fit(r(0.0, 25.0, 1000.0, 700.0), &[], MAIN),
        r(256.0, 150.0, 1000.0, 700.0)
    );
}

#[test]
fn window_place_keeps_the_normal_frame_under_zoom_and_full_screen() {
    let own = r(200.0, 120.0, 1000.0, 700.0);
    let kept = Kept {
        frame: own,
        zoomed: false,
    };
    assert_eq!(next(None, own, false, false), Some(kept));
    assert_eq!(next(Some(kept), own, false, false), None); // nothing new: no write
    let zoomed = Kept {
        frame: own,
        zoomed: true,
    };
    assert_eq!(next(Some(kept), MAIN, true, false), Some(zoomed));
    assert_eq!(next(Some(zoomed), own, false, false), Some(kept));
    assert_eq!(next(Some(kept), MAIN, false, true), None);
    assert_eq!(next(Some(zoomed), MAIN, true, true), None);
    assert_eq!(next(None, MAIN, true, false), None); // its normal frame is not known
}

#[test]
fn window_place_file_that_cannot_be_read_is_no_error() {
    let home = crate::create_test_home().unwrap();
    assert_eq!(load(&home), None);
    let kept = Kept {
        frame: r(-10.5, 30.0, 1000.0, 700.0),
        zoomed: true,
    };
    save(&home, &kept).unwrap();
    assert_eq!(load(&home), Some(kept));
    for bad in [
        "",
        "{",
        "[]",
        r#"{"frame":{"x":1},"zoomed":false}"#,
        r#"{"frame":null,"zoomed":1}"#,
    ] {
        std::fs::write(home.join("window-place.json"), bad).unwrap();
        assert_eq!(load(&home), None, "{bad}");
    }
    std::fs::remove_dir_all(home).unwrap();
}

/// The core of the same home writes its port to `window.json` at each start.
#[test]
fn window_place_and_the_port_file_of_the_core_leave_each_other_alone() {
    let home = crate::create_test_home().unwrap();
    let kept = Kept {
        frame: r(200.0, 120.0, 1000.0, 700.0),
        zoomed: false,
    };
    let port = r#"{"port":4000}"#;
    save(&home, &kept).unwrap();
    std::fs::write(home.join("window.json"), port).unwrap();
    assert_eq!(load(&home), Some(kept));
    save(&home, &kept).unwrap();
    let after = std::fs::read_to_string(home.join("window.json")).unwrap();
    assert_eq!(after, port);
    std::fs::remove_dir_all(home).unwrap();
}

/// The delayed save and the save at close can meet, and so can two apps with one home.
#[test]
fn window_place_saves_at_the_same_time_all_succeed_and_leave_one_whole_file() {
    let home = crate::create_test_home().unwrap();
    std::thread::scope(|s| {
        for n in 0..4 {
            let home = &home;
            s.spawn(move || {
                for i in 0..200 {
                    let kept = Kept {
                        frame: r(f64::from(n), f64::from(i), 1000.0, 700.0),
                        zoomed: n % 2 == 0,
                    };
                    save(home, &kept).unwrap();
                    assert!(load(home).is_some());
                }
            });
        }
    });
    assert_eq!(names(&home), ["window-place.json"]);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn window_place_leaves_no_other_file_after_a_failed_save() {
    let home = crate::create_test_home().unwrap();
    // A folder with this name cannot be replaced by a file.
    std::fs::create_dir(home.join("window-place.json")).unwrap();
    let kept = Kept {
        frame: r(200.0, 120.0, 1000.0, 700.0),
        zoomed: false,
    };
    assert!(save(&home, &kept).is_err());
    assert_eq!(names(&home), ["window-place.json"]);
    std::fs::remove_dir_all(home).unwrap();
}

fn names(home: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(home)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

/// The builder zooms first and then moves the window to its position, which ends the zoom. So the zoom comes after the build.
#[test]
fn window_place_zooms_after_the_window_has_its_position() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs");
    let source = std::fs::read_to_string(path).unwrap();
    let open = &source[source.find("fn open_window(").unwrap()..];
    let open = &open[..open.find("\n}\n").unwrap()];
    let (before, after) = open.split_once(".build()?").unwrap();
    assert!(before.contains(".position(frame.x, frame.y)"));
    assert!(!before.contains(".maximized("));
    assert!(after.contains("window.maximize()"));
}
