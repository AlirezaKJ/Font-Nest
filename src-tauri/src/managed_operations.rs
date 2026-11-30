//! Keeps managed font operations from overlapping.
//!
//! Installing, importing, removing, restoring and discarding all change the same few things: the
//! per-user font folder, the registrations Windows keeps for it, the quarantine, and the ledger
//! that says which of those are `FontNest`'s. Each of them checks before it acts, and a check is
//! only worth something while nobody else can act in between. Two different things can come
//! between, and they need two different answers.
//!
//! - **Another operation in this process.** [`OperationQueue`] lets one change the computer at a
//!   time, in the order they asked. The lock is for the whole computer rather than per font
//!   because fonts are not independent here: two different fonts can want the same registration
//!   name, and one file imported from disk and installed from a provider wants the same path.
//! - **An operation that failed and was never finished.** The queue has moved on, but the journal
//!   still holds an entry the next launch is going to act on. [`JournalClaims`] is what those
//!   entries hold, and the journal refuses to open an entry that wants any of it.
//!
//! The journal asks for an [`OperationTurn`] before it opens an entry, and only the queue can make
//! one. No journal, no operation, and now no turn, no journal.

use tauri::async_runtime::Mutex;

use crate::managed_installations::{OperationKind, OperationStep};
use crate::managed_ownership::names_the_same_path;

/// Proof that the caller is the one operation allowed to change managed fonts right now.
///
/// It is only ever lent, for the length of the work [`OperationQueue::with_turn`] runs, so it can
/// neither be made nor kept by anything that is not holding the turn.
#[derive(Debug)]
pub struct OperationTurn {
    /// Private, so nothing outside this module can build one.
    _held: (),
}

impl OperationTurn {
    /// A turn for a test that works on a ledger and a font folder of its own, where there is
    /// nothing to wait for.
    #[cfg(test)]
    pub const fn for_test() -> Self {
        Self { _held: () }
    }
}

/// The line managed operations wait in.
///
/// The lock is the runtime's own rather than the standard library's because it is handed on in the
/// order it was asked for, which is what makes this a queue, and because an operation that panics
/// gives it up instead of poisoning it for the rest of the session.
#[derive(Debug, Default)]
pub struct OperationQueue {
    turn: Mutex<()>,
}

impl OperationQueue {
    /// Waits for every operation that asked earlier, then runs `work` with the turn held.
    ///
    /// `work` runs to the end on the calling thread, so the turn cannot be lost halfway through by
    /// a future being dropped. Download before asking for a turn, never during it: everybody
    /// behind is waiting.
    ///
    /// # Panics
    ///
    /// Panics when called on a thread driving async work. Managed operations block, so they belong
    /// in `spawn_blocking`. Asking for a turn while already holding one waits forever.
    pub fn with_turn<T>(&self, work: impl FnOnce(&OperationTurn) -> T) -> T {
        let _turn = self.turn.blocking_lock();
        work(&OperationTurn { _held: () })
    }

    /// Whether an operation has the turn at this moment. For telling somebody why they are
    /// waiting, never for deciding whether it is safe to act: the answer can change at once.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.turn.try_lock().is_err()
    }
}

/// One font an unfinished journal entry is still holding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalClaim {
    /// `None` when this build does not know what the operation does. Such an entry is taken to
    /// hold everything it names, because nothing here can say what it left undone.
    pub kind: Option<OperationKind>,
    pub installed_path: String,
    pub registry_value_name: String,
    pub quarantine_path: String,
}

/// Everything the journal's unfinished operations hold.
///
/// An entry that outlived its operation is going to be acted on at the next launch: an install is
/// taken back, a removal is put back. Anything that starts on the same file, registration name or
/// set-aside copy before then would have the ground moved under it, so it waits for that launch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalClaims {
    held: Vec<JournalClaim>,
}

impl JournalClaims {
    #[must_use]
    pub const fn new(held: Vec<JournalClaim>) -> Self {
        Self { held }
    }

    /// Whether an unfinished operation holds anything this step of a new one would change.
    #[must_use]
    pub fn hold_step(&self, kind: OperationKind, step: &OperationStep) -> bool {
        (changes_the_font_folder(kind)
            && self.hold_font(&step.installed_path, &step.registry_value_name))
            || self.hold_copy(&step.quarantine_path)
    }

    /// Whether an unfinished operation holds this installed path, or this registration name.
    #[must_use]
    pub fn hold_font(&self, installed_path: &str, registry_value_name: &str) -> bool {
        self.held
            .iter()
            .filter(|claim| claim.kind.is_none_or(changes_the_font_folder))
            .any(|claim| {
                names_the_same_path(&claim.installed_path, installed_path)
                    || is_the_same_registration(&claim.registry_value_name, registry_value_name)
            })
    }

    /// Whether an unfinished operation holds this set-aside copy. An operation that sets nothing
    /// aside names no copy, and no copy is never held.
    fn hold_copy(&self, quarantine_path: &str) -> bool {
        !quarantine_path.is_empty()
            && self
                .held
                .iter()
                .any(|claim| names_the_same_path(&claim.quarantine_path, quarantine_path))
    }
}

/// Discarding works on a set-aside copy alone. Everything else puts a font into the font folder or
/// takes one out, and registers or unregisters it on the way.
const fn changes_the_font_folder(kind: OperationKind) -> bool {
    match kind {
        OperationKind::Install | OperationKind::Uninstall | OperationKind::Restore => true,
        OperationKind::Discard => false,
    }
}

/// Registry value names are compared the way Windows compares them, without regard to case.
fn is_the_same_registration(left: &str, right: &str) -> bool {
    !left.is_empty() && left.to_lowercase() == right.to_lowercase()
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use super::{JournalClaim, JournalClaims, OperationQueue};
    use crate::managed_installations::{OperationKind, OperationStep};

    fn step() -> OperationStep {
        OperationStep {
            artifact_id: "gf:test:regular".to_owned(),
            display_name: "Test Regular".to_owned(),
            installed_path: r"C:\Fonts\FontNest-aaaaaaaaaaaa-Test.ttf".to_owned(),
            registry_value_name: "Test Regular (TrueType)".to_owned(),
            quarantine_path: r"C:\Data\quarantine\one\FontNest-aaaaaaaaaaaa-Test.ttf".to_owned(),
        }
    }

    fn held_by(kind: Option<OperationKind>) -> JournalClaims {
        let step = step();
        JournalClaims::new(vec![JournalClaim {
            kind,
            installed_path: step.installed_path,
            registry_value_name: step.registry_value_name,
            quarantine_path: step.quarantine_path,
        }])
    }

    /// A step with nothing in common with the one [`step`] describes.
    fn unrelated() -> OperationStep {
        OperationStep {
            artifact_id: "gf:other:regular".to_owned(),
            display_name: "Other Regular".to_owned(),
            installed_path: r"C:\Fonts\FontNest-bbbbbbbbbbbb-Other.ttf".to_owned(),
            registry_value_name: "Other Regular (TrueType)".to_owned(),
            quarantine_path: r"C:\Data\quarantine\two\FontNest-bbbbbbbbbbbb-Other.ttf".to_owned(),
        }
    }

    #[test]
    fn only_one_operation_has_the_turn_at_a_time() {
        let queue = OperationQueue::default();
        let inside = AtomicU32::new(0);
        let most = AtomicU32::new(0);

        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    queue.with_turn(|_| {
                        let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(5));
                        inside.fetch_sub(1, Ordering::SeqCst);
                    });
                });
            }
        });

        assert_eq!(most.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_second_operation_starts_only_once_the_first_has_ended() {
        let queue = OperationQueue::default();
        let ended = AtomicBool::new(false);
        let (started, has_started) = mpsc::channel();
        let (finish, may_finish) = mpsc::channel::<()>();

        std::thread::scope(|scope| {
            let (queue, ended) = (&queue, &ended);
            scope.spawn(move || {
                queue.with_turn(|_| {
                    started.send(()).expect("the test is listening");
                    may_finish.recv().expect("the test says when");
                    ended.store(true, Ordering::SeqCst);
                });
            });
            has_started.recv().expect("the first operation started");
            assert!(queue.is_busy());

            let second = scope.spawn(move || queue.with_turn(|_| ended.load(Ordering::SeqCst)));
            finish.send(()).expect("the first operation is waiting");

            assert!(
                second.join().expect("the second operation ran"),
                "the second operation ran while the first was still going"
            );
        });

        assert!(!queue.is_busy());
    }

    // Where commands wait from. The lock refuses to block a thread that is driving async work, so
    // this is the one place it has to be allowed.
    #[test]
    fn a_turn_can_be_waited_for_on_the_blocking_pool() {
        let queue = Arc::new(OperationQueue::default());
        let inside = Arc::new(AtomicU32::new(0));

        let operations = (0..4)
            .map(|_| {
                let (queue, inside) = (Arc::clone(&queue), Arc::clone(&inside));
                tauri::async_runtime::spawn_blocking(move || {
                    queue.with_turn(|_| {
                        let others = inside.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(5));
                        inside.fetch_sub(1, Ordering::SeqCst);
                        others
                    })
                })
            })
            .collect::<Vec<_>>();
        let others = tauri::async_runtime::block_on(futures_util::future::try_join_all(operations))
            .expect("every operation ran to its end");

        assert_eq!(others, [0; 4], "each had the computer to itself");
    }

    // A panic in one operation must not stop every later one for the rest of the session. The
    // journal entry it left is what keeps the next one off the same font.
    #[test]
    fn an_operation_that_panics_gives_up_its_turn() {
        let queue = OperationQueue::default();

        let panicked = catch_unwind(AssertUnwindSafe(|| {
            queue.with_turn(|_| panic!("an operation that went wrong"));
        }));

        assert!(panicked.is_err());
        assert!(!queue.is_busy());
        assert_eq!(queue.with_turn(|_| 7), 7, "the next operation still runs");
    }

    #[test]
    fn an_unrelated_font_is_never_held() {
        for kind in [
            OperationKind::Install,
            OperationKind::Uninstall,
            OperationKind::Restore,
            OperationKind::Discard,
        ] {
            assert!(!held_by(Some(kind)).hold_step(OperationKind::Install, &unrelated()));
        }
        assert!(!JournalClaims::default().hold_step(OperationKind::Install, &step()));
    }

    #[test]
    fn a_font_is_held_by_its_path_alone_and_by_its_registration_alone() {
        let claims = held_by(Some(OperationKind::Install));

        let same_path = OperationStep {
            installed_path: step().installed_path,
            ..unrelated()
        };
        let same_registration = OperationStep {
            registry_value_name: "TEST REGULAR (truetype)".to_owned(),
            ..unrelated()
        };

        assert!(claims.hold_step(OperationKind::Uninstall, &same_path));
        assert!(
            claims.hold_step(OperationKind::Install, &same_registration),
            "two different fonts can want one registration name"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_path_is_held_however_it_is_written() {
        let claims = held_by(Some(OperationKind::Uninstall));
        let verbatim = OperationStep {
            installed_path: format!(r"\\?\{}", step().installed_path.to_uppercase()),
            ..unrelated()
        };

        assert!(claims.hold_step(OperationKind::Install, &verbatim));
    }

    // A discard names where its font used to be installed, but it only ever touches the copy that
    // was set aside. The font can be installed again meanwhile.
    #[test]
    fn a_discard_holds_the_set_aside_copy_and_nothing_else() {
        let claims = held_by(Some(OperationKind::Discard));
        let install = OperationStep {
            quarantine_path: String::new(),
            ..step()
        };

        assert!(!claims.hold_step(OperationKind::Install, &install));
        assert!(claims.hold_step(OperationKind::Restore, &step()));
        assert!(claims.hold_step(OperationKind::Discard, &step()));
    }

    #[test]
    fn an_install_names_no_copy_so_it_holds_none() {
        let claims = JournalClaims::new(vec![JournalClaim {
            kind: Some(OperationKind::Install),
            installed_path: unrelated().installed_path,
            registry_value_name: unrelated().registry_value_name,
            quarantine_path: String::new(),
        }]);
        let install = OperationStep {
            quarantine_path: String::new(),
            ..step()
        };

        assert!(!claims.hold_step(OperationKind::Install, &install));
        assert!(!claims.hold_step(OperationKind::Discard, &step()));
    }

    #[test]
    fn an_operation_this_build_does_not_know_holds_everything_it_names() {
        let claims = held_by(None);

        assert!(claims.hold_font(&step().installed_path, ""));
        assert!(claims.hold_step(OperationKind::Discard, &step()));
        assert!(!claims.hold_step(OperationKind::Install, &unrelated()));
    }
}
