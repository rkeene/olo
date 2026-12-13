use super::*;
use serde_json::json;

fn open(server: &TestServer, title: &str, key: Option<&str>) -> (DragWindow, Frame) {
    let mut window = DragWindow::open_with_key(server, title, "olo.test.layout", 180, 120, key);
    let frame = wait_until(server, &mut [&mut window], title, |s| s.list_windows().into_iter().find(|w| w.title == title && !w.settling)?.frame);
    (window, frame)
}

fn end_login(server: &mut TestServer) -> Vec<u8> {
    let pid = i32::try_from(server.guard.child.id()).unwrap();
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    let deadline = Instant::now() + Duration::from_secs(10);
    while server.guard.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "server did not finish saving the desktop");
        std::thread::sleep(Duration::from_millis(12));
    }
    std::fs::read(server.guard.dir.join("h/.local/state/olo/desktop-layout.json")).unwrap()
}

#[test]
fn desktop_login_restores_workspace_and_window_groups() {
    let mut first = TestServer::start_desktop("2560x1600", None, Some(None));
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
    let b_frame = wait_until(&first, &mut [&mut a, &mut b, &mut c, &mut d], "second workspace visible", |s| {
        s.list_windows().into_iter().find(|w| w.title == "Blue" && !w.settling)?.frame
    });
    assert_eq!(first.request(&Request::SwitchWorkspace { index: 0, output: None }), Reply::Ok);
    c.destroy();
    d.destroy();
    wait_until(&first, &mut [&mut a, &mut b], "joined clients disconnected", |s| (s.list_windows().len() == 2).then_some(()));
    let saved = end_login(&mut first);
    assert!(!String::from_utf8_lossy(&saved).contains("Green"));
    drop((a, b));

    let next = TestServer::start_desktop("2560x1600", None, Some(Some(&saved)));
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
    let restored_b = wait_until(&next, &mut [&mut a, &mut b, &mut c, &mut d], "restored second workspace visible", |s| {
        s.list_windows().into_iter().find(|w| w.title == "Blue after login" && !w.settling)?.frame
    });
    assert_eq!(restored_b, b_frame);
}

#[test]
fn desktop_login_matches_unkeyed_windows_by_unique_title() {
    let mut previous = TestServer::start_desktop("2560x1600", None, Some(None));
    let (_window, _) = open(&previous, "Private title", None);
    let id = previous.list_windows().into_iter().find(|w| w.title == "Private title").unwrap().id;
    assert_eq!(previous.request(&Request::MoveToWorkspace { id, index: 1, output: None }), Reply::Ok);
    let saved = end_login(&mut previous);
    assert!(!String::from_utf8_lossy(&saved).contains("Private title"));
    let restored = TestServer::start_desktop("2560x1600", None, Some(Some(&saved)));
    let mut window = DragWindow::open_with_key(&restored, "Private title", "olo.test.layout", 180, 120, None);
    wait_until(&restored, &mut [&mut window], "unkeyed window restored from snapshot", |s| {
        s.list_windows().iter().any(|w| w.title == "Private title" && w.workspace == 1).then_some(())
    });

    let place = |title: &str, x: i32, workspace: u32| {
        json!({"app_id":"olo.test.layout", "title":"", "title_fingerprint":blake3::hash(title.as_bytes()).to_hex().to_string(), "x":x, "y":120,
               "workspace":workspace, "grouping":"alone", "minimized":false, "focused":false, "at":1})
    };
    let saved = json!({"version":1, "windows":[
        place("Blue page", 100, 1), place("Green page", 500, 1),
        place("Same page", 800, 1), place("Same page", 1000, 1), place("Moved page", 1200, 1), place("Late app", 1400, 1)
    ], "trees":[]});
    let server = TestServer::start_desktop("2560x1600", None, Some(Some(&serde_json::to_vec(&saved).unwrap())));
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
        (green.workspace == 1 && blue.workspace == 1 && moved.workspace == 2 && late.workspace == 1
            && duplicates.len() == 2 && duplicates.iter().all(|w| w.workspace == 0))
            .then_some(())
    });
}

#[test]
fn desktop_login_forgets_windows_not_restored_in_the_previous_login() {
    let place = |key: &str, workspace: u32| {
        json!({"app_id":"olo.test.layout", "key":key, "title":"", "x":100, "y":120,
               "workspace":workspace, "grouping":"alone", "minimized":false, "focused":false, "at":1})
    };
    let saved = json!({"version":1, "windows":[place("a", 0), place("b", 1)], "trees":[]});
    let mut previous = TestServer::start_desktop("2560x1600", None, Some(Some(&serde_json::to_vec(&saved).unwrap())));
    let (_a, _) = open(&previous, "Amber", Some("a"));
    let saved = end_login(&mut previous);
    let next = TestServer::start_desktop("2560x1600", None, Some(Some(&saved)));
    let (_b, _) = open(&next, "Blue", Some("b"));
    let blue = next.list_windows().into_iter().find(|w| w.title == "Blue").unwrap();
    assert_eq!(blue.workspace, 0);
}

#[test]
fn desktop_login_restores_unkeyed_windows_to_their_tiles() {
    let settings = Some(r#"{"tiling":{"version":1,"default_mode":"auto_tiling","layout":"halves","ungrouped_apps":["olo.test.layout"]}}"#);
    let mut previous = TestServer::start_desktop("2560x1600", settings, Some(None));
    let (mut a, _) = open(&previous, "Amber", None);
    let (mut b, _) = open(&previous, "Blue", None);
    let original = wait_until(&previous, &mut [&mut a, &mut b], "two tiles", |s| {
        let windows = s.list_windows();
        let a = windows.iter().find(|w| w.title == "Amber" && w.tiled && !w.settling)?;
        let b = windows.iter().find(|w| w.title == "Blue" && w.tiled && !w.settling)?;
        Some((a.frame?, b.frame?))
    });
    let saved = end_login(&mut previous);
    drop((a, b));
    let next = TestServer::start_desktop("2560x1600", settings, Some(Some(&saved)));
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
