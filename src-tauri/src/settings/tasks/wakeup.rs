use super::cron::Schedule;
use crate::settings::config::ScheduledTaskItem;
use std::{
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

pub(super) struct CompiledTask {
    pub task: ScheduledTaskItem,
    pub schedule: Schedule,
}

impl CompiledTask {
    pub fn from_config(task: &ScheduledTaskItem) -> Result<Option<Self>, String> {
        let schedule = Schedule::parse(&task.cron)?;
        Ok(task.enabled.then(|| Self {
            task: task.clone(),
            schedule,
        }))
    }
}

#[derive(Default)]
struct State {
    revision: u64,
    tasks: Arc<[CompiledTask]>,
}

#[derive(Default)]
pub(super) struct Wakeup {
    state: Mutex<State>,
    changed: Condvar,
}

impl Wakeup {
    // Publish while holding the preferences lock so concurrent saves keep their order.
    // The worker releases this lock before accessing preferences or running a task.
    pub fn replace(&self, tasks: Vec<CompiledTask>) {
        let mut state = self.state.lock().unwrap();
        state.tasks = tasks.into();
        state.revision = state.revision.wrapping_add(1);
        self.changed.notify_one();
    }

    pub fn snapshot(&self) -> (u64, Arc<[CompiledTask]>) {
        let state = self.state.lock().unwrap();
        (state.revision, Arc::clone(&state.tasks))
    }

    pub fn wait(&self, revision: u64, evaluated_minute: i64) {
        let mut state = self.state.lock().unwrap();
        // The revision also catches changes delivered while the worker was evaluating tasks.
        while state.revision == revision {
            match until_next_minute(
                !state.tasks.is_empty(),
                chrono::Local::now().timestamp_millis(),
                evaluated_minute,
            ) {
                None => state = self.changed.wait(state).unwrap(),
                Some(timeout) => {
                    let (next, result) = self.changed.wait_timeout(state, timeout).unwrap();
                    state = next;
                    if result.timed_out() {
                        break;
                    }
                }
            }
        }
    }
}

fn until_next_minute(active: bool, timestamp_ms: i64, evaluated_minute: i64) -> Option<Duration> {
    active.then(|| {
        if timestamp_ms.div_euclid(60_000) != evaluated_minute {
            // Evaluation or a clock change already crossed the boundary; check the new minute now.
            Duration::ZERO
        } else {
            Duration::from_millis((60_000 - timestamp_ms.rem_euclid(60_000)) as u64)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_has_no_deadline_and_active_waits_for_minute_boundary() {
        assert_eq!(until_next_minute(false, 12_345, 0), None);
        assert_eq!(
            until_next_minute(true, 12_345, 0),
            Some(Duration::from_millis(47_655))
        );
        assert_eq!(
            until_next_minute(true, 60_000, 1),
            Some(Duration::from_secs(60))
        );
        assert_eq!(
            until_next_minute(true, -1, -1),
            Some(Duration::from_millis(1))
        );
        assert_eq!(until_next_minute(true, 60_001, 0), Some(Duration::ZERO));
        assert_eq!(until_next_minute(true, 59_999, 1), Some(Duration::ZERO));
    }

    #[test]
    fn caches_enabled_schedules_and_keeps_notifications_during_evaluation() {
        let wakeup = Wakeup::default();
        let (revision, empty) = wakeup.snapshot();
        assert!(empty.is_empty());
        let mut task = ScheduledTaskItem::default();
        task.cron = "*/5 * * * *".into();
        wakeup.replace(
            CompiledTask::from_config(&task)
                .unwrap()
                .into_iter()
                .collect(),
        );
        // Must return even though notification happened before wait.
        wakeup.wait(revision, 0);
        let (revision, cached) = wakeup.snapshot();
        assert_eq!(cached.len(), 1);
        assert!(Arc::ptr_eq(&cached, &wakeup.snapshot().1));
        task.enabled = false;
        assert!(CompiledTask::from_config(&task).unwrap().is_none());
        wakeup.replace(vec![]);
        wakeup.wait(revision, 0);
        assert!(wakeup.snapshot().1.is_empty());
        assert_eq!(cached.len(), 1);
    }

    #[test]
    fn configuration_change_wakes_an_idle_worker() {
        let wakeup = Arc::new(Wakeup::default());
        let revision = wakeup.snapshot().0;
        let worker = Arc::clone(&wakeup);
        let (sent, received) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            worker.wait(revision, 0);
            sent.send(()).unwrap();
        });
        wakeup.replace(vec![]);
        received.recv_timeout(Duration::from_secs(2)).unwrap();
        thread.join().unwrap();
    }
}
