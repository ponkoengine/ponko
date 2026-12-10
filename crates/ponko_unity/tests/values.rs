//! The accessors of `Value`, the type every field of a Unity object comes
//! back as, and whether a project has any asset with a GUID.

use ponko_unity::*;

/// One of each variant but `Map`, for the accessors' `None` cases.
fn not_maps() -> [Value; 5] {
    [
        Value::Null,
        Value::Scalar("8".into()),
        Value::Seq(vec![Value::Scalar("a".into())]),
        Value::Bytes(vec![1, 2, 3]),
        Value::Numbers(vec![1.0, 2.0]),
    ]
}

#[test]
fn as_map_returns_a_maps_entries_in_file_order() {
    let file = UnityFile::parse(
        "--- !u!4 &1\nTransform:\n  m_LocalPosition: {z: -3, x: 1, y: 2.5}\n  m_Father: {fileID: 0}\n",
    )
    .unwrap();
    let body = &file.objects[0].body;
    let position = body["m_LocalPosition"].as_map().unwrap();
    let keys: Vec<&str> = position.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["z", "x", "y"]);
    assert_eq!(position[1].1.as_str(), Some("1"));
    let top: Vec<&str> = body.as_map().unwrap().iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(top, ["m_LocalPosition", "m_Father"]);
}

#[test]
fn as_map_is_none_for_every_other_variant() {
    for v in not_maps() {
        assert_eq!(v.as_map(), None, "{v:?}");
    }
}

#[test]
fn as_bytes_returns_bytes_and_none_for_every_other_variant() {
    assert_eq!(Value::Bytes(vec![1, 2, 3]).as_bytes(), Some(&[1u8, 2, 3][..]));
    let others = [
        Value::Null,
        Value::Scalar("010203".into()),
        Value::Map(vec![("a".into(), Value::Null)]),
        Value::Seq(vec![]),
        Value::Numbers(vec![1.0, 2.0, 3.0]),
    ];
    for v in others {
        assert_eq!(v.as_bytes(), None, "{v:?}");
    }
}

#[test]
fn a_project_is_empty_until_a_meta_file_has_a_guid() {
    let dir = std::env::temp_dir().join(format!("ponko_unity_empty_project_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Assets")).unwrap();
    // A `.meta` file without a `guid:` line doesn't count.
    std::fs::write(dir.join("Assets/Notes.txt.meta"), "fileFormatVersion: 2\n").unwrap();
    let project = Project::open(&dir).unwrap();
    assert!(project.is_empty());
    assert_eq!(project.len(), 0);

    std::fs::write(
        dir.join("Assets/Lamp.prefab.meta"),
        "fileFormatVersion: 2\nguid: aa11\n",
    )
    .unwrap();
    let project = Project::open(&dir).unwrap();
    assert!(!project.is_empty());
    assert_eq!(project.len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}
