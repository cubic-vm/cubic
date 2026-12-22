/// A qcow2 internal snapshot, addressed by name
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub name: String,
}
