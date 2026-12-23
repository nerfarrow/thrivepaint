//! Long work beside the window, and memory given back after it.

use std::sync::LazyLock;

/// Threads of its own: what the screen asks for in the meantime would otherwise stand in line
/// behind all of it.
static ASIDE: LazyLock<rayon::ThreadPool> = LazyLock::new(|| rayon::ThreadPoolBuilder::new().build().expect("threads"));

/// Runs something that takes a while. Call it on a thread that may wait.
pub fn aside<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    ASIDE.install(f)
}

/// Hands memory that is no longer used back to the system. A picture's tiles come and go by the
/// thousand, on every thread, and Debian's allocator keeps what they leave.
pub fn tidy() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> i32;
        }
        // SAFETY: glibc's own, callable at any time from any thread.
        unsafe { malloc_trim(0) };
    }
}
