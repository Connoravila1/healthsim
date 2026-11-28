//! Data parallelism that can be switched off. With the default-on `parallel` feature this is rayon;
//! without it (the browser has no threads) the same adaptor names run sequentially on the calling thread.
//!
//! Every parallel loop in the model collects in index order and draws its random numbers from streams keyed
//! by (person, month, salt), never from a shared sequence, so the two give identical results.

#[cfg(feature = "parallel")]
pub use rayon::prelude::*;

/// Run `f` with at most `threads` worker threads (a dedicated pool when `parallel` is on, else just `f`).
#[cfg(feature = "parallel")]
pub fn install<R: Send>(threads: usize, f: impl FnOnce() -> R + Send) -> crate::Result<R> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .build()
        .map_err(|e| crate::Error::Invalid(vec![e.to_string()]))?;
    Ok(pool.install(f))
}

/// Run `f` with at most `threads` worker threads (a dedicated pool when `parallel` is on, else just `f`).
#[cfg(not(feature = "parallel"))]
pub fn install<R>(_threads: usize, f: impl FnOnce() -> R) -> crate::Result<R> {
    Ok(f())
}

/// Hardware threads available (1 without the `parallel` feature).
pub fn cores() -> usize {
    #[cfg(feature = "parallel")]
    {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    }
    #[cfg(not(feature = "parallel"))]
    {
        1
    }
}

#[cfg(not(feature = "parallel"))]
pub use sequential::*;

#[cfg(not(feature = "parallel"))]
mod sequential {
    /// `into_par_iter` as `into_iter`.
    pub trait IntoParallelIterator: IntoIterator + Sized {
        /// The sequential iterator.
        fn into_par_iter(self) -> Self::IntoIter {
            self.into_iter()
        }
    }
    impl<T: IntoIterator> IntoParallelIterator for T {}

    /// `par_iter` as `iter`.
    pub trait IntoParallelRefIterator<T> {
        /// The sequential iterator.
        fn par_iter(&self) -> std::slice::Iter<'_, T>;
    }
    impl<T> IntoParallelRefIterator<T> for [T] {
        fn par_iter(&self) -> std::slice::Iter<'_, T> {
            self.iter()
        }
    }

    /// `par_iter_mut` and `par_chunks_mut` as their sequential counterparts.
    pub trait ParallelSliceMut<T> {
        /// The sequential iterator.
        fn par_iter_mut(&mut self) -> std::slice::IterMut<'_, T>;
        /// The sequential chunks.
        fn par_chunks_mut(&mut self, size: usize) -> std::slice::ChunksMut<'_, T>;
    }
    impl<T> ParallelSliceMut<T> for [T] {
        fn par_iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
            self.iter_mut()
        }
        fn par_chunks_mut(&mut self, size: usize) -> std::slice::ChunksMut<'_, T> {
            self.chunks_mut(size)
        }
    }
}
