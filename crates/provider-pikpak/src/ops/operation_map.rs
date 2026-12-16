//! Bounded in-memory `operation -> task id` map of the cloud adapter (the
//! archive adapter shares its cap): the PikPak server has no idempotency key, so a create
//! receipt can only be re-claimed through this process-local mapping
//! (unknown operations must stay `Unknown`, never `Absent`).

use std::collections::VecDeque;

/// Named cap (LOGIC-02/SIMP-02): the newest entries survive; oldest are
/// evicted first when the map is full.
pub(crate) const OPERATION_TASK_CAP: usize = crate::transport::tuning::OPERATION_TASK_CAP;

#[derive(Default)]
pub(crate) struct OperationTaskMap {
    entries: VecDeque<(String, String)>,
}

impl std::fmt::Debug for OperationTaskMap {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OperationTaskMap")
            .field("len", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl OperationTaskMap {
    pub(crate) fn insert(&mut self, operation: String, task_id: String) {
        if let Some((_, known)) = self
            .entries
            .iter_mut()
            .find(|(known, _)| *known == operation)
        {
            *known = task_id;
            return;
        }
        while self.entries.len() >= OPERATION_TASK_CAP {
            self.entries.pop_front();
        }
        self.entries.push_back((operation, task_id));
    }

    pub(crate) fn get(&self, operation: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(known, _)| known == operation)
            .map(|(_, task_id)| task_id.as_str())
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{OPERATION_TASK_CAP, OperationTaskMap};

    #[test]
    fn operation_map_is_bounded() {
        let mut map = OperationTaskMap::default();
        for index in 0..=OPERATION_TASK_CAP {
            map.insert(format!("op-{index}"), format!("task-{index}"));
        }
        assert_eq!(map.entries.len(), OPERATION_TASK_CAP);
        assert_eq!(map.get("op-0"), None);
        assert_eq!(map.get("op-1"), Some("task-1"));
        assert_eq!(
            map.get(&format!("op-{OPERATION_TASK_CAP}")),
            Some(&*format!("task-{OPERATION_TASK_CAP}"))
        );
    }
}
