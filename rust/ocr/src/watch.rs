//! Vigilar una bandera de cancelar mientras corre un trabajo que no la consulta solo.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Corre `work`; si `cancel` pasa a true mientras tanto, llama a `on_cancel` una vez (desde otro
/// hilo). El vigilante termina siempre al acabar `work`, también si `work` entra en pánico (el
/// pánico sigue hacia quien llamó).
pub fn with_cancel<R>(cancel: Option<&AtomicBool>, on_cancel: impl Fn() + Sync, work: impl FnOnce() -> R) -> R {
    let Some(flag) = cancel else {
        return work();
    };
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        let (done, on_cancel) = (&done, &on_cancel);
        s.spawn(move || {
            while !done.load(Ordering::Relaxed) {
                if flag.load(Ordering::Relaxed) {
                    on_cancel();
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let _finished = Finished(done);
        work()
    })
}

struct Finished<'a>(&'a AtomicBool);

impl Drop for Finished<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    #[test]
    fn a_panic_in_the_work_does_not_leave_the_watcher_waiting() {
        // Revisión de Codex: con `cancel` presente y sin activar, un pánico dejaba al vigilante
        // en su bucle y `scope` esperando para siempre.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let never = AtomicBool::new(false);
            let r = std::panic::catch_unwind(|| with_cancel(Some(&never), || {}, || -> () { panic!("OCR falso") }));
            let _ = tx.send(r.is_err());
        });
        assert!(rx.recv_timeout(Duration::from_secs(10)).expect("quedó bloqueado"), "el pánico debe seguir hacia quien llamó");
    }

    #[test]
    fn cancel_calls_on_cancel_once_while_the_work_runs() {
        let (cancel, calls) = (AtomicBool::new(false), AtomicUsize::new(0));
        let start = Instant::now();
        with_cancel(Some(&cancel), || {
            calls.fetch_add(1, Ordering::Relaxed);
        }, || {
            cancel.store(true, Ordering::Relaxed);
            while calls.load(Ordering::Relaxed) == 0 && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(with_cancel(None, || unreachable!(), || 7), 7);
    }
}
