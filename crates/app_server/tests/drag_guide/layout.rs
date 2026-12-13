//! A reload through the runtime layout file, with real Wayland tags.

use super::*;
use serde_json::{Value, json};

pub(super) const FILE: &str = "olo-layout-wayland-1.json";

fn open(server: &TestServer, title: &str, key: Option<&str>) -> (DragWindow, Frame) {
    let mut window = DragWindow::open_with_key(server, title, "olo.test.layout", 180, 120, key);
    let frame = wait_until(server, &mut [&mut window], title, |s| s.list_windows().into_iter().find(|w| w.title == title && !w.settling)?.frame);
    (window, frame)
}

fn save(server: &mut TestServer) -> PathBuf {
    assert!(matches!(server.request(&Request::Quit), Reply::Ok));
    let deadline = Instant::now() + HANG_GUARD;
    while server.guard.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "server did not finish saving the layout");
        std::thread::sleep(Duration::from_millis(12));
    }
    server.guard.dir.join("r").join(FILE)
}

fn end_login(server: &mut TestServer) {
    let pid = i32::try_from(server.guard.child.id()).unwrap();
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    let deadline = Instant::now() + HANG_GUARD;
    while server.guard.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "server did not finish saving the desktop");
        std::thread::sleep(Duration::from_millis(12));
    }
}

#[test]
fn keyed_windows_return_without_saving_or_logging_their_titles() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let place = |key: Option<&str>, title: &str, x: i32| {
        json!({"app_id":"olo.test.layout", "key":key, "title":title, "x":x, "y":120,
               "workspace":0, "minimized":false, "focused":false, "at":now})
    };
    // An older server wrote all the titles. The two keyed windows now
    // have one another's titles. The other two can only return by title.
    let old = [place(Some("a"), "PrivateAmber", 80), place(Some("b"), "PrivateBlue", 360), place(None, "PrivateGreen", 640), place(None, "PrivateRed", 920)];
    let settings = Some(r#"{"tiling":{"ungrouped_apps":["olo.test.layout"]}}"#);
    let mut first = TestServer::launch("2560x1600", settings, Some(&serde_json::to_vec(&old).unwrap()), None);
    let (_a, a) = open(&first, "PrivateBlue", Some("a"));
    let (_b, b) = open(&first, "PrivateAmber", Some("b"));
    let (_green, green) = open(&first, "PrivateGreen", None);
    let (_red, red) = open(&first, "PrivateRed", None);
    assert_eq!([b.x - a.x, green.x - b.x, red.x - green.x], [280; 3]);

    // Also save a place remembered when its client disconnected.
    drop(open(&first, "PrivateViolet", Some("c")));
    wait_until(&first, &mut [], "client gone", |s| (s.list_windows().len() == 4).then_some(()));
    // A client can still be open after a close request. Check that log too.
    let id = first.list_windows()[0].id;
    assert_eq!(first.request(&Request::Activate { id }), Reply::Ok);
    assert_eq!(first.request(&Request::Close { id }), Reply::Ok);
    let saved = std::fs::read(save(&mut first)).unwrap();
    let places: Vec<Value> = serde_json::from_slice(&saved).unwrap();
    assert_eq!(places.len(), 5);
    for key in ["a", "b", "c"] {
        let p = places.iter().find(|p| p["key"] == key).unwrap();
        // Older readers require a string here, even with a restore key.
        assert_eq!(p["title"], "");
    }
    for title in ["PrivateGreen", "PrivateRed"] {
        assert!(places.iter().any(|p| p["key"].is_null() && p["title"] == title));
    }
    let log = std::fs::read_to_string(first.guard.dir.join("layout.log")).unwrap();
    assert!(!log.is_empty() && !log.contains("Private"), "{log}");

    let next = TestServer::launch("2560x1600", settings, Some(&saved), None);
    let (_second, second) = open(&next, "PrivateSilver", Some("b"));
    let (_first, first) = open(&next, "PrivateGold", Some("a"));
    let (_red, again_red) = open(&next, "PrivateRed", None);
    let (_green, again_green) = open(&next, "PrivateGreen", None);
    assert_eq!([first, second, again_red, again_green], [a, b, red, green]);
}

#[test]
fn desktop_login_restores_workspace_and_window_groups() {
    let mut first = TestServer::launch_desktop("2560x1600", None, None, None, Some(None));
    let (mut a, _) = open(&first, "Amber", Some("a"));
    let (mut b, _) = open(&first, "Blue", Some("b"));
    let (mut c, _) = open(&first, "Green", None);
    let (mut d, _) = open(&first, "Gold", None);
    let id = |title: &str| first.list_windows().into_iter().find(|w| w.title == title).unwrap().id;
    let (a_id, b_id, c_id, d_id) = (id("Amber"), id("Blue"), id("Green"), id("Gold"));
    assert_eq!(first.request(&Request::UngroupWindow { id: a_id }), Reply::Ok);
    assert_eq!(first.request(&Request::UngroupWindow { id: b_id }), Reply::Ok);
    assert_eq!(first.request(&Request::MoveToWorkspace { id: b_id, index: 1, output: None }), Reply::Ok);
    assert_eq!(first.request(&Request::GroupWindow { id: c_id, with: d_id, index: None }), Reply::Ok);
    let original = wait_until(&first, &mut [&mut a, &mut b, &mut c, &mut d], "separate windows and joined group", |s| {
        let windows = s.list_windows();
        let get = |title: &str| windows.iter().find(|w| w.title == title);
        let (a, b, c, d) = (get("Amber")?, get("Blue")?, get("Green")?, get("Gold")?);
        (a.workspace == 0 && b.workspace == 1 && a.group.is_none() && b.group.is_none() && c.group.is_some() && c.group == d.group).then_some((a.frame?, c.frame?))
    });
    assert_eq!(first.request(&Request::SwitchWorkspace { index: 1, output: None }), Reply::Ok);
    let b_frame = wait_until(&first, &mut [&mut a, &mut b, &mut c, &mut d], "second workspace visible", |s| s.list_windows().into_iter().find(|w| w.title == "Blue" && !w.settling)?.frame);
    assert_eq!(first.request(&Request::SwitchWorkspace { index: 0, output: None }), Reply::Ok);
    c.destroy();
    d.destroy();
    wait_until(&first, &mut [&mut a, &mut b], "joined clients disconnected", |s| (s.list_windows().len() == 2).then_some(()));
    end_login(&mut first);
    let saved = std::fs::read(first.guard.dir.join("h/.local/state/olo/desktop-layout.json")).unwrap();
    drop((a, b));

    let next = TestServer::launch_desktop("2560x1600", None, None, None, Some(Some(&saved)));
    let mut b = DragWindow::open_with_key(&next, "Blue after login", "olo.test.layout", 180, 120, Some("b"));
    let (mut d, _) = open(&next, "Gold", None);
    let (mut a, _) = open(&next, "Amber after login", Some("a"));
    let (mut c, _) = open(&next, "Green", None);
    let restored = wait_until(&next, &mut [&mut a, &mut b, &mut c, &mut d], "previous workspace and groups", |s| {
        let windows = s.list_windows();
        let get = |title: &str| windows.iter().find(|w| w.title == title);
        let (a, b, c, d) = (get("Amber after login")?, get("Blue after login")?, get("Green")?, get("Gold")?);
        (a.workspace == 0 && b.workspace == 1 && a.group.is_none() && b.group.is_none() && c.group.is_some() && c.group == d.group).then_some((a.frame?, c.frame?))
    });
    assert_eq!(restored, original);
    assert_eq!(next.request(&Request::SwitchWorkspace { index: 1, output: None }), Reply::Ok);
    let restored_b =
        wait_until(&next, &mut [&mut a, &mut b, &mut c, &mut d], "restored second workspace visible", |s| s.list_windows().into_iter().find(|w| w.title == "Blue after login" && !w.settling)?.frame);
    assert_eq!(restored_b, b_frame);
}

#[test]
fn desktop_login_matches_unkeyed_windows_by_unique_title() {
    let mut previous = TestServer::launch_desktop("2560x1600", None, None, None, Some(None));
    let (_window, _) = open(&previous, "Private title", None);
    let id = previous.list_windows().into_iter().find(|w| w.title == "Private title").unwrap().id;
    assert_eq!(previous.request(&Request::MoveToWorkspace { id, index: 1, output: None }), Reply::Ok);
    end_login(&mut previous);
    let saved = std::fs::read_to_string(previous.guard.dir.join("h/.local/state/olo/desktop-layout.json")).unwrap();
    assert!(!saved.contains("Private title"), "saved desktop contains a window title");
    assert!(saved.contains(&blake3::hash(b"Private title").to_hex().to_string()));
    let restored = TestServer::launch_desktop("2560x1600", None, None, None, Some(Some(saved.as_bytes())));
    let mut window = DragWindow::open_with_key(&restored, "Private title", "olo.test.layout", 180, 120, None);
    wait_until(&restored, &mut [&mut window], "unkeyed window restored from snapshot", |s| s.list_windows().iter().any(|w| w.title == "Private title" && w.workspace == 1).then_some(()));

    let place = |title: &str, x: i32, workspace: u32| {
        json!({"app_id":"olo.test.layout", "title":"", "title_fingerprint":blake3::hash(title.as_bytes()).to_hex().to_string(), "x":x, "y":120,
               "workspace":workspace, "grouping":"alone", "minimized":false, "focused":false, "at":1})
    };
    let saved = json!({"version":1, "windows":[
        place("Blue page", 100, 1), place("Green page", 500, 1),
        place("Same page", 800, 1), place("Same page", 1000, 1), place("Moved page", 1200, 1), place("Late app", 1400, 1)
    ], "trees":[]});
    let server = TestServer::launch_desktop("2560x1600", None, None, None, Some(Some(&serde_json::to_vec(&saved).unwrap())));
    let mut green = DragWindow::open_with_key(&server, "Green page", "olo.test.layout", 180, 120, None);
    let (mut blue, _) = open(&server, "Loading blue", None);
    let (mut moved, _) = open(&server, "Loading moved", None);
    let moved_id = server.list_windows().into_iter().find(|w| w.title == "Loading moved").unwrap().id;
    assert_eq!(server.request(&Request::MoveToWorkspace { id: moved_id, index: 2, output: None }), Reply::Ok);
    blue.toplevel.set_title("Blue page".into());
    blue.surface.commit();
    blue.sync("late blue title");
    moved.toplevel.set_title("Moved page".into());
    moved.surface.commit();
    moved.sync("late moved title");
    let mut late = DragWindow::open_with_key(&server, "Late app", "", 180, 120, None);
    wait_until(&server, &mut [&mut late], "window without app id", |s| s.list_windows().iter().any(|w| w.title == "Late app").then_some(()));
    late.toplevel.set_app_id("olo.test.layout".into());
    late.surface.commit();
    late.sync("late app id");
    let mut same1 = DragWindow::open_with_key(&server, "Same page", "olo.test.layout", 180, 120, None);
    let mut same2 = DragWindow::open_with_key(&server, "Same page", "olo.test.layout", 180, 120, None);
    wait_until(&server, &mut [&mut green, &mut blue, &mut moved, &mut late, &mut same1, &mut same2], "unkeyed windows restored by title", |s| {
        let windows = s.list_windows();
        let green = windows.iter().find(|w| w.title == "Green page")?;
        let blue = windows.iter().find(|w| w.title == "Blue page")?;
        let moved = windows.iter().find(|w| w.title == "Moved page")?;
        let late = windows.iter().find(|w| w.title == "Late app")?;
        let duplicates: Vec<_> = windows.iter().filter(|w| w.title == "Same page").collect();
        (green.workspace == 1 && blue.workspace == 1 && moved.workspace == 2 && late.workspace == 1 && duplicates.len() == 2 && duplicates.iter().all(|w| w.workspace == 0)).then_some(())
    });
}

#[test]
fn desktop_login_forgets_windows_not_restored_in_the_previous_login() {
    let place = |key: &str, workspace: u32| {
        json!({"app_id":"olo.test.layout", "key":key, "title":"", "x":100, "y":120,
               "workspace":workspace, "grouping":"alone", "minimized":false, "focused":false, "at":1})
    };
    let saved = json!({"version":1, "windows":[place("a", 0), place("b", 1)], "trees":[]});
    let mut previous = TestServer::launch_desktop("2560x1600", None, None, None, Some(Some(&serde_json::to_vec(&saved).unwrap())));
    let (_a, _) = open(&previous, "Amber", Some("a"));
    end_login(&mut previous);
    let saved = std::fs::read(previous.guard.dir.join("h/.local/state/olo/desktop-layout.json")).unwrap();

    let next = TestServer::launch_desktop("2560x1600", None, None, None, Some(Some(&saved)));
    let (_b, _) = open(&next, "Blue", Some("b"));
    let blue = next.list_windows().into_iter().find(|w| w.title == "Blue").unwrap();
    assert_eq!(blue.workspace, 0);
}

const HALVES: &str = r#"{"tiling":{"version":1,"default_mode":"auto_tiling","layout":"halves"}}"#;

#[test]
fn desktop_login_restores_unkeyed_windows_to_their_tiles() {
    let settings = Some(r#"{"tiling":{"version":1,"default_mode":"auto_tiling","layout":"halves","ungrouped_apps":["olo.test.layout"]}}"#);
    let mut previous = TestServer::launch_desktop("2560x1600", settings, None, None, Some(None));
    let (mut a, _) = open(&previous, "Amber", None);
    let (mut b, _) = open(&previous, "Blue", None);
    let original = wait_until(&previous, &mut [&mut a, &mut b], "two tiles", |s| {
        let windows = s.list_windows();
        let a = windows.iter().find(|w| w.title == "Amber" && w.tiled && !w.settling)?;
        let b = windows.iter().find(|w| w.title == "Blue" && w.tiled && !w.settling)?;
        Some((a.frame?, b.frame?))
    });
    end_login(&mut previous);
    let saved = std::fs::read(previous.guard.dir.join("h/.local/state/olo/desktop-layout.json")).unwrap();
    drop((a, b));
    let next = TestServer::launch_desktop("2560x1600", settings, None, None, Some(Some(&saved)));
    let (mut b, _) = open(&next, "Loading blue", None);
    b.toplevel.set_title("Blue".into());
    b.surface.commit();
    b.sync("late tiled title");
    let (mut a, _) = open(&next, "Amber", None);
    let restored = wait_until(&next, &mut [&mut a, &mut b], "two tiles restored", |s| {
        let windows = s.list_windows();
        let a = windows.iter().find(|w| w.title == "Amber" && w.tiled && !w.settling)?;
        let b = windows.iter().find(|w| w.title == "Blue" && w.tiled && !w.settling)?;
        Some((a.frame?, b.frame?))
    });
    assert_eq!(restored, original);
}

fn tiled(tiles: &[Tile]) -> TestServer {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let place = |slot: u64, key: &str, tile: Tile| {
        json!({"app_id":"olo.test.layout", "key":key, "title":"", "x":80, "y":120,
               "workspace":0, "grouping":"alone", "minimized":false, "focused":false, "at":now, "slot":slot,
               "tile":tile, "screen":["HEADLESS-1",[0,0,1280,800]]})
    };
    let places: Vec<_> = tiles.iter().zip(["a", "b", "c", "d"]).enumerate().map(|(i, (&tile, key))| place(i as u64 + 1, key, tile)).collect();
    TestServer::launch("2560x1600", Some(HALVES), Some(&serde_json::to_vec(&places).unwrap()), None)
}

#[test]
fn keyed_windows_keep_distinct_tiles_without_a_saved_tree() {
    let server = tiled(&[Tile::Left, Tile::TopRight, Tile::BottomRight]);
    // The first window brings the tree back. The bottom tile arrives before the top one.
    let (_a, left) = open(&server, "Amber", Some("a"));
    let (_c, bottom) = open(&server, "Blue", Some("c"));
    let (_b, top) = open(&server, "Green", Some("b"));
    assert!(left.x < top.x && top.x == bottom.x && top.y < bottom.y, "{left:?} {top:?} {bottom:?}");
}

#[test]
fn closed_tiles_keep_their_places_without_writing_titles() {
    let mut server = tiled(&[Tile::TopLeft, Tile::BottomLeft, Tile::TopRight, Tile::BottomRight]);
    let (a, _) = open(&server, "PrivateAmber", Some("a"));
    let (mut b, _) = open(&server, "Blue", Some("b"));
    let (mut c, _) = open(&server, "Green", Some("c"));
    let (mut d, _) = open(&server, "Gold", Some("d"));

    // Close one by hand, leaving no placement. Two clients disconnect
    // with the same title, leaving a placement each.
    let id = server.list_windows().into_iter().find(|w| w.title == "PrivateAmber").unwrap().id;
    assert_eq!(server.request(&Request::Close { id }), Reply::Ok);
    a.destroy();
    let before = wait_until(&server, &mut [&mut b, &mut c, &mut d], "Blue beside Green and Gold", |s| {
        let ws = s.list_windows();
        let frame = |name| ws.iter().find(|w| w.title == name && w.tiled && !w.settling)?.frame;
        let (blue, top, bottom) = (frame("Blue")?, frame("Green")?, frame("Gold")?);
        (ws.len() == 3 && blue.height > top.height && top.y == blue.y && top.x == bottom.x && top.y < bottom.y).then_some([top, bottom])
    });
    for w in [&mut c, &mut d] {
        w.toplevel.set_title("PrivateViolet".into());
        w.surface.commit();
        w.sync("title changed");
    }
    c.destroy();
    d.destroy();
    wait_until(&server, &mut [&mut b], "Blue fills the display", |s| {
        let ws = s.list_windows();
        (ws.len() == 1 && !ws[0].settling && ws[0].frame?.width > before[0].width && ws[0].frame?.height > before[0].height).then_some(())
    });
    let file = save(&mut server);
    let tiles = std::fs::read_to_string(file.with_extension("tiles.json")).unwrap();
    assert!(!tiles.contains("Private") && !tiles.contains("Green") && !tiles.contains("Gold"), "{tiles}");

    let next = TestServer::launch("2560x1600", Some(HALVES), Some(&std::fs::read(file).unwrap()), Some(tiles.as_bytes()));
    let (mut blue, _) = open(&next, "Blue", Some("b"));
    let (mut lower, _) = open(&next, "Silver", Some("d"));
    let (mut upper, _) = open(&next, "Teal", Some("c"));
    let returned = wait_until(&next, &mut [&mut blue, &mut lower, &mut upper], "three tiles back", |s| {
        let ws = s.list_windows();
        let frame = |name| ws.iter().find(|w| w.title == name && w.tiled && !w.settling)?.frame;
        Some([frame("Teal")?, frame("Silver")?])
    });
    assert_eq!(returned, before, "{tiles}");
}
