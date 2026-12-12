use super::*;

pub(in crate::Graphics::Presentation::Frame::FgTelemetry) fn log_rescue_step(frame: u32, step: RescueStep) {
    let s = |ms: u64| ms as f64 / 1000.0;
    match step {
        RescueStep::Began {
            attempt,
            off_ms,
            why,
        } => {
            let (why, count, seconds) = match why {
                RescueWhy::Kept { count, span_ms } => (
                    "presents kept showing one frame with a missing tag",
                    count,
                    s(span_ms),
                ),
                RescueWhy::CameBack { after_ms } => {
                    ("the mode came back after attempt 1", 0, s(after_ms))
                }
                RescueWhy::Forced { after_ms } => (
                    "forced after the world",
                    0,
                    s(after_ms),
                ),
            };
            tracing::info!(
                frame,
                attempt,
                off_s = s(off_ms),
                why,
                one_frame_presents = count,
                seconds,
                "frame generation rescue: attempt {attempt} of 2: frame generation off for {} s, then on again",
                s(off_ms)
            );
        }
        RescueStep::OffOver { attempt, held_ms } => tracing::info!(
            frame,
            attempt,
            held_s = s(held_ms),
            "frame generation rescue: attempt {attempt}'s off is over; on again at the next present with an upscaling"
        ),
        RescueStep::CameBack { attempt, after_ms } => tracing::info!(
            frame,
            attempt,
            seconds = s(after_ms),
            "frame generation rescue: the mode came back after attempt {attempt}'s switch-on; {}",
            if attempt == 1 {
                "attempt 2 follows"
            } else {
                "no more attempts in this cycle (the next no sooner than 30 s after its start)"
            }
        ),
        RescueStep::StayedAway { attempt } => tracing::info!(
            frame,
            attempt,
            "frame generation rescue: the mode did not come back within 10 s of attempt {attempt}'s switch-on; the cycle is over"
        ),
    }
}
