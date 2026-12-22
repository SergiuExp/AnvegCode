//! The running tasks of a view.

use gpui_kit::Task;

/// Keeps a view's tasks alive until they finish or the view closes, and
/// lets go of the finished ones, so a view that starts one for every save
/// or refresh doesn't grow for as long as it is open.
#[derive(Default)]
pub struct TaskList(Vec<Task<()>>);

impl TaskList {
    pub fn push(&mut self, task: Task<()>) {
        self.0.retain(|t| !t.is_ready());
        self.0.push(task);
    }
}

impl From<Task<()>> for TaskList {
    fn from(task: Task<()>) -> Self {
        Self(vec![task])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgets_finished_tasks() {
        let mut tasks = TaskList::default();
        for _ in 0..200 {
            tasks.push(Task::ready(()));
        }
        assert_eq!(tasks.0.len(), 1);
    }
}
