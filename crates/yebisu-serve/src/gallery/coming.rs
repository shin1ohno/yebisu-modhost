//! Installations that were asked for and are not over yet. One can wait long for
//! another, and whoever stops or removes its entry meanwhile calls it off.

use std::sync::{
    Arc, Mutex, PoisonError, Weak,
    atomic::{AtomicBool, Ordering},
};

/// What one request holds until it is answered.
#[derive(Clone, Debug, Default)]
pub struct Ticket(Arc<AtomicBool>);

impl Ticket {
    pub fn is_called_off(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
pub struct Coming(Mutex<Vec<(String, Weak<AtomicBool>)>>);

impl Coming {
    /// Call it when the request arrives, not when its turn comes.
    pub fn ask(&self, key: &str) -> Ticket {
        let ticket = Ticket::default();
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|(_, one)| one.strong_count() > 0);
        all.push((key.to_owned(), Arc::downgrade(&ticket.0)));
        ticket
    }

    /// Says whether there was one.
    pub fn call_off(&self, key: &str) -> bool {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let of_key = all.iter().filter(|(of, _)| of == key);
        let mut is_one = false;
        for ticket in of_key.filter_map(|(_, one)| one.upgrade()) {
            ticket.store(true, Ordering::SeqCst);
            is_one = true;
        }
        is_one
    }
}
