use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(10 * 60);

struct SystemTest {
    dir: PathBuf,
}

impl SystemTest {
    fn new() -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).with_file_name("system-test");
        fs::create_dir_all(&dir).unwrap();
        let test = Self { dir };
        println!("Removing leftovers of an earlier run");
        test.remove_instance();
        test
    }

    fn build_command(&self, args: &[&str]) -> Command {
        println!("$ {}", args.join(" "));
        let mut command = Command::new(env!("CARGO_BIN_EXE_cubic"));
        command.args(args).current_dir(&self.dir);
        command.stdin(Stdio::null()).env_remove("SNAP_USER_COMMON");
        for var in [
            "HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "LOCALAPPDATA",
            "TEMP",
        ] {
            command.env(var, &self.dir);
        }
        command
    }

    // On Windows the VM instance would keep a captured pipe open
    fn run(&self, args: &[&str]) -> bool {
        let mut child = self.build_command(args).spawn().unwrap();
        let start = Instant::now();
        while start.elapsed() < COMMAND_TIMEOUT {
            if let Some(status) = child.try_wait().unwrap() {
                return status.success();
            }
            thread::sleep(Duration::from_millis(100));
        }
        println!("Timed out after {} seconds", COMMAND_TIMEOUT.as_secs());
        child.kill().ok();
        child.wait().ok();
        false
    }

    fn remove_instance(&self) {
        self.run(&["stop", "--kill", "--wait", "smoke"]);
        self.run(&["delete", "--yes", "smoke"]);
    }
}

impl Drop for SystemTest {
    fn drop(&mut self) {
        if thread::panicking() {
            self.run(&["log", "smoke"]);
            self.remove_instance();
        }
    }
}

#[test]
#[ignore = "boots a VM instance"]
fn test_use_a_vm_from_create_to_delete() {
    let test = SystemTest::new();

    let create = [
        "create", "smoke", "-i", "alpine", "--cpus", "1", "--memory", "1G", "--disk", "2G",
    ];
    assert!(test.run(&create));
    assert!(test.run(&["start", "--wait", "smoke"]));

    let mut command = test.build_command(&["exec", "smoke", "--", "nproc; exit 7"]);
    let output = command.stderr(Stdio::inherit()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "1");
    assert_eq!(output.status.code(), Some(7));

    let content = b"first line\nsecond line\n\x00\xff";
    fs::write(test.dir.join("input.txt"), content).unwrap();
    fs::remove_file(test.dir.join("output.txt")).ok();
    assert!(test.run(&["cp", "input.txt", "smoke:input.txt"]));
    assert!(test.run(&["cp", "smoke:input.txt", "output.txt"]));
    assert_eq!(fs::read(test.dir.join("output.txt")).unwrap(), content);

    assert!(test.run(&["stop", "--wait", "smoke"]));
    assert!(test.run(&["log", "smoke"]));
    assert!(test.run(&["delete", "--yes", "smoke"]));
    assert!(!test.run(&["show", "smoke"]));
}
