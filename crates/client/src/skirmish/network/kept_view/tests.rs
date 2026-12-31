//! What the kept control groups survive, and when they are written. That the file goes with its
//! ticket is tested in `ticket/tests.rs`, and the way back in `tests/net_session_tests.rs`.

use std::time::Instant;

use super::*;

type AnyError = Box<dyn std::error::Error>;
type TestResult = Result<(), AnyError>;

const KEY: MatchKey = MatchKey::from_bytes([7; 8]);
const OTHER_KEY: MatchKey = MatchKey::from_bytes([8; 8]);

fn selection(group: usize, members: impl IntoIterator<Item = u32>) -> BattleSelection {
    let mut selection = BattleSelection::default();
    selection.extend(members.into_iter().map(EntityId));
    selection.assign_group(group);
    selection
}

fn camera(x: f32) -> RtsCamera {
    RtsCamera {
        target: Vec2::new(x, 20.5),
        distance: 14.0,
        ..RtsCamera::default()
    }
}

fn encoded(selection: &BattleSelection) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode(selection, &camera(3.0), KEY, &mut bytes);
    bytes
}

/// A folder with a ticket's file in it.
fn ticket() -> Result<(tempfile::TempDir, PathBuf), AnyError> {
    let home = tempfile::tempdir()?;
    let path = home.path().join("one.ticket");
    std::fs::write(&path, b"")?;
    Ok((home, path))
}

fn finish(keeper: &mut ViewKeeper) {
    let begun = Instant::now();
    while !keeper.is_writer_done() {
        assert!(begun.elapsed() < Duration::from_secs(60), "it never ends");
        std::thread::yield_now();
    }
}

#[test]
fn the_fullest_groups_and_the_camera_come_back_as_they_were() -> TestResult {
    let (_home, path) = ticket()?;
    let mut selection = BattleSelection::default();
    selection.extend((0..2000).map(EntityId));
    for index in 0..CONTROL_GROUP_COUNT {
        selection.assign_group(index);
    }
    let last = CONTROL_GROUP_COUNT - 1;
    selection.select_only(EntityId(u32::MAX));
    selection.assign_group(last);
    write(&path, &encoded(&selection))?;
    let view = KeptView::read(&path, KEY).ok_or("a view")?;
    assert_eq!(view.camera, (Vec2::new(3.0, 20.5), 14.0));
    assert_eq!(view.groups[last], selection.group(last));
    assert_eq!(view.groups[0], selection.group(0)[..MEMBERS_LIMIT]);

    let mut camera = RtsCamera {
        max_distance: 10.0,
        ..RtsCamera::default()
    };
    view.point(&mut camera);
    assert_eq!(
        (camera.target, camera.distance),
        (Vec2::new(3.0, 20.5), 10.0)
    );
    Ok(())
}

#[test]
fn the_saved_places_come_back_under_their_keys() -> TestResult {
    let [first, second, third, last] = CAMERA_BOOKMARK_KEYS;
    let mut saved = camera(3.0);
    let near = (Vec2::new(40.0, 8.5), 9.0);
    let far = (Vec2::new(-1.0, 60.0), 14.0);
    saved.bookmarks.extend([(first, near), (last, far)]);
    let mut bytes = Vec::new();
    encode(&BattleSelection::default(), &saved, KEY, &mut bytes);
    for length in 0..bytes.len() {
        assert_eq!(KeptView::decode(&bytes[..length], KEY), None, "{length}");
    }
    let view = KeptView::decode(&bytes, KEY).ok_or("a view")?;
    let mut camera = RtsCamera {
        max_distance: 10.0,
        ..RtsCamera::default()
    };
    view.point(&mut camera);
    assert_eq!(camera.bookmarks.get(&first), Some(&near));
    assert_eq!(camera.bookmarks.get(&last), Some(&(far.0, 10.0)));
    assert!([second, third]
        .iter()
        .all(|key| !camera.recall_bookmark(key)));
    Ok(())
}

/// The first version had no saved places.
#[test]
fn a_file_of_the_version_before_is_left_aside() -> TestResult {
    let (_home, path) = ticket()?;
    let mut old = encoded(&selection(4, [1, 5]));
    old.truncate(old.len() - 8 - CAMERA_BOOKMARK_KEYS.len());
    old[HEAD.len() - 1] = 1;
    let digest = digest(&old, KEY);
    old.extend_from_slice(&digest.to_le_bytes());
    std::fs::write(beside(&path), old)?;
    assert_eq!(KeptView::read(&path, KEY), None);
    Ok(())
}

#[test]
fn a_missing_damaged_foreign_or_too_large_file_gives_nothing() -> TestResult {
    let (_home, path) = ticket()?;
    assert_eq!(KeptView::read(&path, KEY), None, "missing");
    let whole = encoded(&selection(4, [1, 5, 9]));
    assert!(KeptView::decode(&whole, KEY).is_some());
    assert_eq!(KeptView::decode(&whole, OTHER_KEY), None, "another match");
    for length in 0..whole.len() {
        assert_eq!(KeptView::decode(&whole[..length], KEY), None, "{length}");
    }
    for index in 0..whole.len() {
        let mut bent = whole.clone();
        bent[index] ^= 0x81;
        assert_eq!(KeptView::decode(&bent, KEY), None, "{index}");
        // With a digest that fits it need only not panic.
        let body = bent.len() - 8;
        let fitting = digest(&bent[..body], KEY);
        bent[body..].copy_from_slice(&fitting.to_le_bytes());
        let _ = KeptView::decode(&bent, KEY);
    }
    let mut long = whole.clone();
    long.resize(1 << 20, 0);
    for content in [&whole[..40], b"", b"something else", &long] {
        std::fs::write(beside(&path), content)?;
        assert_eq!(KeptView::read(&path, KEY), None);
    }
    std::fs::remove_file(beside(&path))?;
    std::fs::create_dir(beside(&path))?;
    assert_eq!(KeptView::read(&path, KEY), None, "a folder");
    Ok(())
}

#[test]
fn a_change_is_written_once_and_at_most_once_a_second() -> TestResult {
    let (_home, path) = ticket()?;
    let mut keeper = ViewKeeper::default();
    keeper.follow(&path, KEY, false);
    let old = selection(4, [1, 5]);
    keeper.look(&old, &camera(3.0), KEY, Duration::ZERO);
    finish(&mut keeper);
    let kept = |x: f32, selection: &BattleSelection| {
        KeptView::read(&path, KEY).is_some_and(|it| {
            it.camera == (Vec2::new(x, 20.5), 14.0) && it.groups[4] == selection.group(4)
        })
    };
    assert!(kept(3.0, &old));

    // Nothing has changed, so nothing is written, and the storage stays.
    keeper.look(&old, &camera(3.0), KEY, INTERVAL);
    let storage = |keeper: &ViewKeeper| [keeper.current.as_ptr(), keeper.written.as_ptr()];
    let before = storage(&keeper);
    keeper.look(&old, &camera(3.0), KEY, INTERVAL);
    assert!(keeper.writer.is_none());
    assert_eq!(storage(&keeper), before);

    let new = selection(4, [5, 6, 7]);
    keeper.look(&new, &camera(3.0), KEY, INTERVAL / 2);
    assert!(keeper.writer.is_none(), "too soon");
    keeper.look(&new, &camera(4.0), KEY, INTERVAL / 2);
    finish(&mut keeper);
    assert!(kept(4.0, &new));

    // The ticket is renewed: the new one gets a file though nothing has changed.
    let renewed = path.with_file_name("two.ticket");
    std::fs::write(&renewed, b"")?;
    keeper.follow(&renewed, KEY, false);
    keeper.look(&new, &camera(4.0), KEY, Duration::ZERO);
    finish(&mut keeper);
    assert!(KeptView::read(&renewed, KEY).is_some());
    Ok(())
}

#[test]
fn a_failed_write_stops_nothing_and_is_tried_again() -> TestResult {
    let home = tempfile::tempdir()?;
    let path = home.path().join("gone").join("one.ticket");
    let mut keeper = ViewKeeper::default();
    keeper.follow(&path, KEY, false);
    let selection = selection(7, [2]);
    keeper.look(&selection, &camera(3.0), KEY, Duration::ZERO);
    finish(&mut keeper);
    assert!(keeper.has_warned);
    std::fs::create_dir(home.path().join("gone"))?;
    std::fs::write(&path, b"")?;
    keeper.look(&selection, &camera(3.0), KEY, INTERVAL);
    finish(&mut keeper);
    assert!(KeptView::read(&path, KEY).is_some());
    Ok(())
}

#[test]
fn a_write_that_ends_after_its_ticket_has_gone_leaves_no_file() -> TestResult {
    let (home, path) = ticket()?;
    std::fs::remove_file(&path)?;
    write(&path, &encoded(&selection(4, [1])))?;
    assert_eq!(std::fs::read_dir(home.path())?.count(), 0);
    Ok(())
}
