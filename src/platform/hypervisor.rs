#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hypervisor {
    None,
    Kvm,
    Hvf,
    Whpx,
    Nvmm,
}
