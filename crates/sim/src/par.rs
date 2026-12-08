//! Platform shims so the sim also runs in the browser (wasm32): a wall-clock `Instant` and a
//! parallel map. Native keeps real threads; wasm runs the same jobs one after another in the same
//! order, so results are identical.

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;
#[cfg(target_arch = "wasm32")]
pub use web_time::Instant;

/// `items.iter().map(f).collect()`, with one scoped thread per item on native targets.
/// Output order always matches input order.
#[cfg(not(target_arch = "wasm32"))]
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    std::thread::scope(|scope| {
        let f = &f;
        let hs: Vec<_> = items.iter().map(|it| scope.spawn(move || f(it))).collect();
        hs.into_iter().map(|h| h.join().expect("sim worker thread")).collect()
    })
}

/// Browser build: no threads, same order.
#[cfg(target_arch = "wasm32")]
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    items.iter().map(f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn par_map_keeps_input_order() {
        let v: Vec<u32> = (0..16).collect();
        assert_eq!(par_map(&v, |x| x * 2), v.iter().map(|x| x * 2).collect::<Vec<_>>());
    }
}
