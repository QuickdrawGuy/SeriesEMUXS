use super::*;

#[test]
fn backoff_state_respects_startup_audio_grace_and_phases() {
    let t0 = Instant::now();
    let mut st = BackoffState::new(t0);

    assert_eq!(st.decide_with_startup(t0, false, true), Action::Yield);
    assert_eq!(st.streak, 0);

    assert_eq!(st.decide_with_startup(t0, true, false), Action::Yield);
    assert_eq!(st.streak, 0);

    let mut t = t0;
    for _ in 0..7 {
        assert_eq!(st.decide_with_startup(t, false, false), Action::Yield);
        t += Duration::from_micros(25);
    }

    assert_eq!(
        st.decide_with_startup(t, false, false),
        Action::HighResWait(PHASE1_WAIT_100NS)
    );

    let mut t2 = t;
    for _ in 0..10 {
        t2 += Duration::from_micros(40);
        let _ = st.decide_with_startup(t2, false, false);
    }
    assert_eq!(
        st.decide_with_startup(t2 + Duration::from_micros(10), false, false),
        Action::HighResWait(PHASE2_WAIT_100NS)
    );

    let after_work = t2 + Duration::from_micros(200);
    assert_eq!(
        st.decide_with_startup(after_work, false, false),
        Action::Yield
    );
    assert_eq!(st.streak, 1);
}

#[test]
fn waits_exports_are_registered() {
    assert_eq!(
        crate::Runtime::Registry::lookup("kernel32.dll", "Sleep"),
        Some(Sleep as *const () as usize)
    );
    assert_eq!(
        crate::Runtime::Registry::lookup("kernel32.dll", "SleepEx"),
        Some(SleepEx as *const () as usize)
    );
    assert_eq!(
        crate::Runtime::Registry::lookup("kernel32.dll", "SwitchToThread"),
        Some(SwitchToThread as *const () as usize)
    );
}
