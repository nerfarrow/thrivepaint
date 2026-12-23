//! Work on a model goes on beside the window, and the window asks now and then whether it is done.

use super::{work::Done, Work};
use crate::effect::Stop;
use std::{
    sync::{mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError}, Arc},
    time::{Duration, Instant},
};

pub struct Job {
    from: Receiver<Result<Done, String>>,
    got: Option<Result<Done, String>>,
    stop: Arc<Stop>,
    pub begun: Instant,
}

const WRONG: &str = "Something went wrong there. The model is as it was.";

impl Job {
    pub fn start(work: Work, size: (u32, u32)) -> Job {
        let (to, from) = channel();
        let stop = Arc::new(Stop::default());
        let s = stop.clone();
        // If it breaks off nothing comes, and that is heard too.
        std::thread::spawn(move || to.send(work.run(size, &s)));
        Job { from, got: None, stop, begun: Instant::now() }
    }

    pub fn done(&mut self) -> bool {
        if self.got.is_none() {
            self.got = match self.from.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Disconnected) => Some(Err(WRONG.into())),
                Err(TryRecvError::Empty) => None,
            };
        }
        self.got.is_some()
    }

    /// Waits for it.
    pub fn end(mut self) -> Result<Done, String> {
        while !self.done() {
            match self.from.recv_timeout(Duration::from_secs(1)) {
                Ok(r) => self.got = Some(r),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
            }
        }
        self.got.take().expect("it is done")
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.stop();
    }
}
