//! Session groups: create, rename, collapse, reorder, delete, assign.
use neil_core::SessionId;
use neil_storage::*;

#[test]
fn group_lifecycle() {
    let db = Db::open_in_memory().unwrap();
    let a = db.create_group("Auth epic", GroupSource::User, 1).unwrap();
    let b = db.create_group("Billing", GroupSource::Auto, 2).unwrap();
    let (s1, s2, s3) = (SessionId::new(), SessionId::new(), SessionId::new());
    assert!(
        db.assign_sessions(&[s1.clone(), s2.clone()], Some(a), None)
            .unwrap()
    );
    // Insert at the front; s3 moves out of nowhere, s2 moves from a to b.
    assert!(
        db.assign_sessions(std::slice::from_ref(&s3), Some(a), Some(0))
            .unwrap()
    );
    assert!(
        db.assign_sessions(std::slice::from_ref(&s2), Some(b), None)
            .unwrap()
    );
    let g = db.groups_all().unwrap();
    assert_eq!(g[0].members, vec![s3.clone(), s1.clone()]);
    assert_eq!(g[1].members, vec![s2.clone()]);
    assert_eq!(g[1].source, GroupSource::Auto);
    assert!(db.rename_group(a, "Auth").unwrap());
    assert!(db.set_group_collapsed(a, true).unwrap());
    assert!(db.move_group(b, 0).unwrap());
    let g = db.groups_all().unwrap();
    assert_eq!((g[0].id, g[1].id), (b, a));
    assert_eq!((g[1].title.as_str(), g[1].collapsed), ("Auth", true));
    // Unknown group: nothing written.
    assert!(
        !db.assign_sessions(std::slice::from_ref(&s1), Some(999), None)
            .unwrap()
    );
    assert_eq!(db.groups_all().unwrap()[1].members.len(), 2);
    // Ungroup, then delete: members go, the other group stays.
    assert!(db.assign_sessions(&[s1], None, None).unwrap());
    assert!(db.delete_group(a).unwrap());
    let g = db.groups_all().unwrap();
    assert_eq!(g.len(), 1);
    assert!(!db.delete_group(a).unwrap());
    assert!(db.session_tokens_since(0).unwrap().is_empty());
}
