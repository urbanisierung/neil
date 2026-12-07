//! `reach` per session (stage-spec.md §2.1) on fixtures F and F2.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;
use neil_core::sync_status::SourceAge;
use neil_ui::stage::reach::{Answer, Attach, Reach, Stream, reach, reach_all, source_as_of};
use stage_fixture::*;

fn fixtures() -> [(Fixture, usize); 2] {
    [(fixture_f(), F_WATCHED), (fixture_f2(), F2_WATCHED)]
}

#[test]
fn reach_matches_the_fixture_meta() {
    for (f, watched) in fixtures() {
        let all = reach_all(&f.views, &[]);
        assert_eq!(all.len(), f.views.len(), "parallel to the views");
        for ((v, m), r) in f.views.iter().zip(&f.meta).zip(&all) {
            assert_eq!(*r, reach(v, false), "reach_all agrees with reach");
            assert_eq!(r.stream == Stream::None, m.watched, "{}", v.title);
            assert_eq!(r.answer == Answer::Here, !m.watched, "{}", v.title);
            if let Some(a) = &m.ask {
                assert_eq!(r.answer == Answer::Here, a.here, "{}", v.title);
                assert_eq!(r.answer == Answer::Away, !a.here, "{}", v.title);
            }
        }
        let n = all.iter().filter(|r| r.stream == Stream::None).count();
        assert_eq!(n, watched);
        let here = (f.meta.iter().zip(&all))
            .filter(|(m, r)| m.ask.is_some() && r.answer == Answer::Here)
            .count();
        assert_eq!(here, f.counts.asks_here);
    }
}

#[test]
fn hosted_is_live_here_and_never_away() {
    for (f, _) in fixtures() {
        for (v, m) in f.views.iter().zip(&f.meta).filter(|(_, m)| !m.watched) {
            for off in [false, true] {
                let want = Reach {
                    stream: Stream::Live,
                    answer: Answer::Here,
                    attach: Attach::Off,
                };
                assert_eq!(reach(v, off), want, "{} {:?}", v.title, m.kind);
            }
        }
    }
}

/// I19: `stream: none` never comes with the guard path, and `here` never without a stream.
#[test]
fn stream_none_never_answers_here() {
    for (f, _) in fixtures() {
        for off in [false, true] {
            let profiles: Vec<String> = if off { vec!["default".into()] } else { vec![] };
            for r in reach_all(&f.views, &profiles) {
                assert_eq!(r.stream == Stream::Live, r.answer == Answer::Here);
                assert!(r.stream == Stream::None || r.attach == Attach::Off);
            }
        }
    }
}

#[test]
fn attach_is_off_when_the_login_is_marked_unavailable() {
    let f = fixture_f();
    for r in reach_all(&f.views, &["default".to_string()]) {
        assert_eq!(r.attach, Attach::Off);
    }
    // Another profile's mark does not turn this profile's attach off.
    let other = reach_all(&f.views, &["other".to_string()]);
    assert_eq!(other, reach_all(&f.views, &[]));
    assert!(other.iter().any(|r| r.attach != Attach::Off));
}

#[test]
fn attach_follows_what_the_attach_action_accepts() {
    let f = fixture_f();
    let i = f.meta.iter().position(|m| m.watched).unwrap();
    let mut v = f.views[i].clone();
    // The fixture's watched sessions are `running`: Neil's own process for them has not
    // ended, so the attach action refuses now.
    assert_eq!(reach(&v, false).attach, Attach::WhenStopped);
    v.facts.status = "exited".into();
    assert_eq!(reach(&v, false).attach, Attach::Offered);
    assert_eq!(reach(&v, true).attach, Attach::Off);
    v.archived = true;
    assert_eq!(reach(&v, false).attach, Attach::Off);
    v.archived = false;
    // No claude.ai id: no link and nothing to attach.
    v.cloud_session_id = None;
    let r = reach(&v, false);
    assert_eq!(
        (r.stream, r.answer, r.attach),
        (Stream::None, Answer::None, Attach::Off)
    );
}

#[test]
fn an_attached_cloud_session_is_hosted() {
    let f = fixture_f();
    let i = f.meta.iter().position(|m| m.watched).unwrap();
    let mut v = f.views[i].clone();
    // `claude --cloud <id>` runs in a Neil terminal: the state comes from that terminal.
    v.facts.state = "needs_me".into();
    let r = reach(&v, false);
    assert_eq!((r.stream, r.answer), (Stream::Live, Answer::Here));
    for s in ["in_cloud", "discovered", "cloud_quiet", "cloud_waiting"] {
        v.facts.state = s.into();
        assert_eq!(reach(&v, false).stream, Stream::None, "{s}");
    }
}

#[test]
fn source_as_of_is_the_last_good_check_per_source() {
    let age = |id: &str, ok_at, failed: Option<i64>| SourceAge {
        id: id.into(),
        ok_at,
        failed: failed.map(|t| (t, "rate limit".into())),
    };
    let cfg = neil_core::config::load_str(include_str!("../../../examples/neil.toml")).unwrap();
    assert_eq!(source_as_of(&[], &cfg.source), Default::default());
    let snap = [
        age("cloud", Some(NOW - 400), None),
        // A failed newer read does not move the last good check.
        age("cloud-api", Some(NOW - 90), Some(NOW - 5)),
        age("prs", Some(NOW - 30), None),
        age("unknown", Some(NOW), None),
    ];
    let a = source_as_of(&snap, &cfg.source);
    assert_eq!(a.cloud, Some(NOW - 90), "the newest good cloud read");
    assert_eq!(a.github, Some(NOW - 30));
    // An id the config does not know counts by its name (the demo records "cloud").
    let demo = source_as_of(&[age("cloud", Some(7), None), age("x", None, None)], &[]);
    assert_eq!((demo.cloud, demo.github), (Some(7), None));
}
