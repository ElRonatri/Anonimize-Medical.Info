//! Grupo de sesiones de un motor (RapidOCR): una por hilo de trabajo, cargadas al primer uso.
//!
//! * `get` presta una sesión libre; si no hay y aún no se llegó al máximo, carga otra; si no,
//!   espera a que otro hilo devuelva la suya. Al soltar el préstamo vuelve al grupo.
//! * `configure` cambia el máximo y los hilos por sesión (al empezar un lote). Las sesiones
//!   cargadas con otra configuración se descartan (las prestadas, al devolverse).
//! * `release` descarta las sesiones libres (tras el reposo, como en Python).

use std::ops::Deref;
use std::sync::{Condvar, Mutex, MutexGuard};

struct State<T> {
    free: Vec<T>,
    created: usize,
    max: usize,
    threads: Option<usize>,
    generation: u64,
}

pub struct Pool<T> {
    state: Mutex<State<T>>,
    cv: Condvar,
}

pub struct Lease<'a, T> {
    pool: &'a Pool<T>,
    item: Option<T>,
    generation: u64,
}

impl<T> Deref for Lease<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.item.as_ref().expect("sesión prestada")
    }
}

impl<T> Drop for Lease<'_, T> {
    fn drop(&mut self) {
        let Some(item) = self.item.take() else { return };
        let mut st = self.pool.lock();
        if st.generation == self.generation {
            st.free.push(item);
        } // de otra configuración: se descarta (ya no cuenta en `created`)
        drop(st);
        self.pool.cv.notify_one();
    }
}

impl<T> Pool<T> {
    pub fn new(max: usize, threads: Option<usize>) -> Self {
        let state = State { free: vec![], created: 0, max: max.max(1), threads, generation: 0 };
        Pool { state: Mutex::new(state), cv: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Máximo de sesiones y hilos de cada una. Sin cambios, conserva las cargadas.
    pub fn configure(&self, max: usize, threads: Option<usize>) {
        let mut st = self.lock();
        let max = max.max(1);
        if st.max == max && st.threads == threads {
            return;
        }
        st.free.clear();
        (st.created, st.max, st.threads) = (0, max, threads);
        st.generation += 1;
        drop(st);
        self.cv.notify_all();
    }

    /// Presta una sesión; `load(hilos)` crea una nueva cuando hace falta (fuera del candado).
    pub fn get(&self, load: impl FnOnce(Option<usize>) -> Result<T, String>) -> Result<Lease<'_, T>, String> {
        let mut st = self.lock();
        loop {
            let generation = st.generation;
            if let Some(item) = st.free.pop() {
                return Ok(Lease { pool: self, item: Some(item), generation });
            }
            if st.created < st.max {
                st.created += 1;
                let threads = st.threads;
                drop(st);
                let loaded = load(threads);
                let mut st = self.lock();
                return match loaded {
                    Ok(item) => Ok(Lease { pool: self, item: Some(item), generation }),
                    Err(e) => {
                        if st.generation == generation {
                            st.created -= 1;
                        }
                        drop(st);
                        self.cv.notify_one();
                        Err(e)
                    }
                };
            }
            st = self.cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Descarta las sesiones libres. Devuelve cuántas había.
    pub fn release(&self) -> usize {
        let mut st = self.lock();
        let n = st.free.len();
        st.free.clear();
        st.created -= n;
        n
    }

    /// (cargadas, libres)
    pub fn stats(&self) -> (usize, usize) {
        let st = self.lock();
        (st.created, st.free.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn one_session_per_thread_up_to_the_maximum() {
        let pool = Arc::new(Pool::new(3, Some(2)));
        let loads = Arc::new(AtomicUsize::new(0));
        let busy = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let (pool, loads, busy, peak) = (pool.clone(), loads.clone(), busy.clone(), peak.clone());
                std::thread::spawn(move || {
                    for _ in 0..5 {
                        let s = pool
                            .get(|threads| {
                                assert_eq!(threads, Some(2));
                                Ok(loads.fetch_add(1, Ordering::SeqCst))
                            })
                            .unwrap();
                        let now = busy.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(2));
                        assert!(*s < 3);
                        busy.fetch_sub(1, Ordering::SeqCst);
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(loads.load(Ordering::SeqCst), 3, "nunca más sesiones que el máximo");
        assert_eq!(peak.load(Ordering::SeqCst), 3, "las 3 sesiones se usaron a la vez");
        assert_eq!(pool.stats(), (3, 3));
        assert_eq!(pool.release(), 3);
        assert_eq!(pool.stats(), (0, 0));
    }

    #[test]
    fn configure_discards_old_sessions_and_failed_loads_free_the_slot() {
        let pool: Pool<u32> = Pool::new(2, None);
        let a = pool.get(|_| Ok(1)).unwrap();
        drop(pool.get(|_| Ok(2)).unwrap());
        assert_eq!(pool.stats(), (2, 1));
        pool.configure(2, None); // sin cambios: se conservan
        assert_eq!(pool.stats(), (2, 1));
        pool.configure(1, Some(4));
        assert_eq!(pool.stats(), (0, 0));
        drop(a); // de la configuración anterior: no vuelve al grupo
        assert_eq!(pool.stats(), (0, 0));
        assert!(pool.get(|_| Err("modelos".into())).is_err());
        assert_eq!(pool.stats(), (0, 0));
        let b = pool.get(|t| Ok(t.unwrap_or(0) as u32)).unwrap();
        assert_eq!(*b, 4);
    }
}
