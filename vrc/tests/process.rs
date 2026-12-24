//! Programs that several threads start at once.

use std::process::{Command, Stdio};
use std::sync::{Barrier, mpsc};
use std::thread;
use std::time::Duration;
use vrc::process::{output, start};

/// How many programs that go on start in each round, and as many that end at once.
const AT_ONCE: usize = 4;
const ROUNDS: usize = 150;

/// How long a program that ends at once may take on a busy computer.
const LONGEST: Duration = Duration::from_secs(60);

#[test]
fn what_a_program_wrote_is_there_when_it_ends_though_others_go_on() {
    for round in 0..ROUNDS {
        let together = Barrier::new(2 * AT_ONCE);
        let (ended, all_ended) = mpsc::channel();
        thread::scope(|scope| {
            let going = [(); AT_ONCE].map(|()| {
                scope.spawn(|| {
                    together.wait();
                    let mut cat = Command::new("/bin/cat");
                    start(cat.stdin(Stdio::piped()).stdout(Stdio::null())).unwrap()
                })
            });
            for _ in 0..AT_ONCE {
                let (ended, together) = (ended.clone(), &together);
                scope.spawn(move || {
                    together.wait();
                    let said = output(Command::new("/bin/echo").arg("word")).unwrap();
                    assert_eq!(said.stdout, b"word\n");
                    ended.send(()).unwrap();
                });
            }
            let going = going.map(|one| one.join().unwrap());
            // Those that go on end only after all others have, or it would take forever.
            let is_right = (0..AT_ONCE).all(|_| all_ended.recv_timeout(LONGEST).is_ok());
            for mut cat in going {
                drop(cat.stdin.take());
                cat.wait().unwrap();
            }
            assert!(is_right, "in round {round} a program waited for another");
        });
    }
}
