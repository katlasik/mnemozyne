//! How many new explain jobs each client may queue (ADR 0050): `/api/explanations` needs no login, so without a limit
//! anyone could keep the judge worker busy with made-up answers.

use std::{
    collections::{hash_map::DefaultHasher, HashMap, VecDeque},
    hash::{Hash, Hasher},
    sync::Mutex,
    time::Duration,
};

use axum::http::HeaderMap;
use tokio::time::Instant;

/// The viewer's address and port, which CloudFront adds to every request it passes on (`198.51.100.10:46532`).
pub const VIEWER_ADDRESS_HEADER: &str = "cloudfront-viewer-address";
/// The client of a request without CloudFront's header (a local run, the API's own URL): all of them share one limit.
const UNKNOWN_CLIENT: &str = "";

/// What each client queued within the window, by client address.
pub struct JobLimit {
    max: usize,
    window: Duration,
    /// When each job was queued and a hash of it, oldest first. Hashes, so no transcript is kept here.
    clients: Mutex<HashMap<String, VecDeque<(Instant, u64)>>>,
}

impl JobLimit {
    /// At most `max` new jobs per client within any `window`.
    pub fn new(max: usize, window: Duration) -> Self {
        Self { max, window, clients: Mutex::default() }
    }

    /// The `jobs` `client` may queue at `now`, in order: one it queued within the window is free (the summary asks
    /// again for what is missing), a new one counts while the client queued fewer than `max`.
    pub fn admit<T: Hash>(&self, client: &str, jobs: Vec<T>, now: Instant) -> Vec<T> {
        let mut clients = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        clients.retain(|_, queued| {
            while queued.front().is_some_and(|&(at, _)| now.duration_since(at) >= self.window) {
                queued.pop_front();
            }
            !queued.is_empty()
        });
        let queued = clients.entry(client.to_string()).or_default();
        let admitted: Vec<T> = jobs
            .into_iter()
            .filter(|job| {
                let hash = hash(job);
                if queued.iter().any(|&(_, h)| h == hash) {
                    return true;
                }
                let room = queued.len() < self.max;
                if room {
                    queued.push_back((now, hash));
                }
                room
            })
            .collect();
        if queued.is_empty() {
            clients.remove(client);
        }
        admitted
    }
}

fn hash(job: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    job.hash(&mut hasher);
    hasher.finish()
}

/// The client's IP address as CloudFront saw it, without the port. Never logged (AGENTS.md).
pub fn client(headers: &HeaderMap) -> &str {
    headers
        .get(VIEWER_ADDRESS_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|address| address.rsplit_once(':'))
        .map_or(UNKNOWN_CLIENT, |(ip, _port)| ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_secs(600);

    #[test]
    fn a_client_queues_at_most_max_new_jobs_and_the_rest_wait_for_the_window() {
        let limit = JobLimit::new(2, WINDOW);
        let start = Instant::now();
        assert_eq!(limit.admit("a", vec![1, 2, 3], start), [1, 2]);
        assert_eq!(limit.admit("a", vec![4], start + WINDOW / 2), Vec::<i32>::new());
        assert_eq!(limit.admit("a", vec![3, 4, 5], start + WINDOW), [3, 4]);
    }

    #[test]
    fn a_job_already_queued_within_the_window_is_free() {
        let limit = JobLimit::new(2, WINDOW);
        let start = Instant::now();
        assert_eq!(limit.admit("a", vec![1, 2], start), [1, 2]);
        assert_eq!(limit.admit("a", vec![2, 1, 3], start + WINDOW / 2), [2, 1]);
    }

    #[test]
    fn each_client_has_its_own_limit() {
        let limit = JobLimit::new(1, WINDOW);
        let now = Instant::now();
        assert_eq!(limit.admit("a", vec![1, 2], now), [1]);
        assert_eq!(limit.admit("b", vec![1, 2], now), [1]);
    }

    #[test]
    fn clients_whose_jobs_are_all_older_than_the_window_are_forgotten() {
        let limit = JobLimit::new(1, WINDOW);
        let start = Instant::now();
        limit.admit("a", vec![1], start);
        limit.admit("b", vec![1], start + WINDOW);
        assert_eq!(limit.clients.lock().unwrap().keys().collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn the_client_is_cloudfronts_viewer_address_without_the_port() {
        let with =
            |address: &str| HeaderMap::from_iter([(VIEWER_ADDRESS_HEADER.parse().unwrap(), address.parse().unwrap())]);
        assert_eq!(client(&with("198.51.100.10:46532")), "198.51.100.10");
        assert_eq!(client(&with("2001:db8::1:46532")), "2001:db8::1");
        assert_eq!(client(&HeaderMap::new()), UNKNOWN_CLIENT);
    }
}
