use crate::models::{DataSize, Snapshot};

#[derive(Debug)]
pub struct QcowImage {
    pub virtual_size: DataSize,
    pub snapshots: Vec<Snapshot>,
}

impl QcowImage {
    pub fn has_snapshot(&self, name: &str) -> bool {
        self.snapshots.iter().any(|snapshot| snapshot.name == name)
    }
}
