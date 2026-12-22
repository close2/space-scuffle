//! Work on a list spread over a few threads, for the loads of startup and of a match.
//!
//! # Responsibility
//! Owns [`map_in_parallel`], which applies one function to every item of a list, and
//! [`load_workers`], how many threads a load may take.
//!
//! # Invariants
//! - The results are in the items' order whatever order they finish in, so a load gives the same
//!   result on every machine.
//! - The threads end before the call returns, and a panic in the work is the caller's.

use std::num::NonZeroUsize;
use std::sync::{Mutex, PoisonError};

/// The most threads one load takes. Decoding is CPU-bound; the development server gives this
/// project 16 CPUs, and eight leave half of them to the jobs running beside a GPU test child
/// (other agents' builds and CPU tests).
const MAX_LOAD_WORKERS: usize = 8;

/// The threads a load takes: the host's available parallelism, at most [`MAX_LOAD_WORKERS`], and
/// one when the host cannot say.
pub(crate) fn load_workers() -> NonZeroUsize {
    std::thread::available_parallelism().map_or(NonZeroUsize::MIN, |available| {
        NonZeroUsize::new(available.get().min(MAX_LOAD_WORKERS)).unwrap_or(NonZeroUsize::MIN)
    })
}

/// Applies `work` to every item on up to `workers` scoped threads, each taking the next item
/// when it is free, and returns the results in the items' order whatever order they finish in.
/// A panic in `work` is resumed on the calling thread.
pub(crate) fn map_in_parallel<T: Send, R: Send>(
    items: Vec<T>,
    workers: NonZeroUsize,
    work: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    let count = items.len();
    let queue = Mutex::new(items.into_iter().enumerate());
    let mut slots: Vec<Option<R>> = std::iter::repeat_with(|| None).take(count).collect();
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers.get().min(count))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        // A poisoned queue only means another worker panicked; its panic is
                        // resumed below, and the iterator itself is intact.
                        let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                        let Some((index, item)) = next else {
                            break done;
                        };
                        done.push((index, work(item)));
                    }
                })
            })
            .collect();
        for thread in threads {
            match thread.join() {
                Ok(done) => {
                    for (index, result) in done {
                        slots[index] = Some(result);
                    }
                }
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
    });
    // Every item was taken by exactly one worker, so every slot is filled.
    slots.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_in_parallel_keeps_the_items_order() {
        let items: Vec<u64> = (0..100).collect();
        for workers in [1, 4, 200] {
            let workers = NonZeroUsize::new(workers).unwrap_or(NonZeroUsize::MIN);
            let squares = map_in_parallel(items.clone(), workers, |item| item * item);
            assert_eq!(
                squares,
                items.iter().map(|item| item * item).collect::<Vec<_>>()
            );
        }
        assert_eq!(
            map_in_parallel(Vec::<u8>::new(), NonZeroUsize::MIN, |item| item),
            Vec::<u8>::new()
        );
    }
}
