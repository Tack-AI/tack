//! Adaptive frame pacing for streaming content. Expensive content frames are
//! spaced by their recent render cost; interactive view changes only observe
//! the minimum interval and are never held behind the content median.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const MIN_FRAME_INTERVAL: Duration = Duration::from_millis(16);
const MAX_CONTENT_INTERVAL: Duration = Duration::from_millis(100);
const COST_HISTORY: usize = 5;

#[derive(Debug, Default)]
pub(crate) struct FramePacer {
    last_content: Option<Instant>,
    last_view: Option<Instant>,
    content_costs: VecDeque<Duration>,
}

impl FramePacer {
    pub(crate) fn content_due(&self, now: Instant) -> bool {
        self.any_due(now)
            && self
                .last_content
                .is_none_or(|last| now.saturating_duration_since(last) >= self.content_interval())
    }

    pub(crate) fn view_due(&self, now: Instant) -> bool {
        self.any_due(now)
    }

    /// Record a content frame at its start time and its measured render
    /// cost. Starting the next frame at `start + 2 * median_cost` bounds
    /// streaming render work to roughly half a core.
    pub(crate) fn record_content(&mut self, now: Instant, cost: Duration) {
        self.last_content = Some(now);
        self.content_costs.push_back(cost);
        while self.content_costs.len() > COST_HISTORY {
            self.content_costs.pop_front();
        }
    }

    pub(crate) fn record_view(&mut self, now: Instant) {
        self.last_view = Some(now);
    }

    fn any_due(&self, now: Instant) -> bool {
        let last = match (self.last_content, self.last_view) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        last.is_none_or(|last| now.saturating_duration_since(last) >= MIN_FRAME_INTERVAL)
    }

    fn content_interval(&self) -> Duration {
        if self.content_costs.is_empty() {
            return MIN_FRAME_INTERVAL;
        }
        let mut costs: Vec<Duration> = self.content_costs.iter().copied().collect();
        costs.sort_unstable();
        let median = costs[costs.len() / 2];
        (median * 2).clamp(MIN_FRAME_INTERVAL, MAX_CONTENT_INTERVAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_frames_and_view_changes_stay_responsive() {
        let start = Instant::now();
        let mut pacer = FramePacer::default();
        assert!(pacer.content_due(start));
        pacer.record_content(start, Duration::from_millis(80));
        assert!(!pacer.view_due(start));
        assert!(pacer.view_due(start + MIN_FRAME_INTERVAL));
        pacer.record_view(start + MIN_FRAME_INTERVAL);
        assert!(!pacer.content_due(start + MIN_FRAME_INTERVAL));
    }

    #[test]
    fn content_interval_is_twice_the_recent_median() {
        let start = Instant::now();
        let mut pacer = FramePacer::default();
        for (index, cost) in [10, 30, 20].into_iter().enumerate() {
            pacer.record_content(
                start + Duration::from_millis(index as u64),
                Duration::from_millis(cost),
            );
        }
        let at = start + Duration::from_millis(2);
        assert!(!pacer.content_due(at + Duration::from_millis(39)));
        assert!(pacer.content_due(at + Duration::from_millis(40)));
    }

    #[test]
    fn content_interval_is_clamped_and_history_is_bounded() {
        let start = Instant::now();
        let mut pacer = FramePacer::default();
        pacer.record_content(start, Duration::from_millis(1));
        assert!(pacer.content_due(start + MIN_FRAME_INTERVAL));
        for index in 0..10 {
            pacer.record_content(
                start + Duration::from_millis(100 + index),
                Duration::from_millis(200),
            );
        }
        assert_eq!(pacer.content_costs.len(), COST_HISTORY);
        assert!(!pacer.content_due(start + Duration::from_millis(199)));
        assert!(pacer.content_due(start + Duration::from_millis(209)));
    }
}
