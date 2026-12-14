//! Add requests waiting for the add box: from the browser extension, the API
//! and the search panel's link resolver. They arrive on other threads, often
//! several at once ("Download selected links" sends each link), and the window
//! shows them one at a time, in the order they came.

use std::collections::VecDeque;
use std::sync::Mutex;

use sdm_core::AddRequest;

#[derive(Default)]
pub struct AddInbox {
    waiting: Mutex<VecDeque<AddRequest>>,
}

impl AddInbox {
    /// Keep a request until the add box is free.
    pub fn push(&self, req: AddRequest) {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).push_back(req);
    }

    /// The next request to show. None while the add box is open: it may hold
    /// the user's edits to an earlier link, or a link they typed themselves.
    pub fn next(&self, box_open: bool) -> Option<AddRequest> {
        if box_open {
            return None;
        }
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }

    /// Whether any request is waiting.
    pub fn has_waiting(&self) -> bool {
        !self.waiting.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn link(url: &str) -> AddRequest {
        AddRequest { url: url.into(), ..AddRequest::default() }
    }

    #[test]
    fn a_browser_batch_shows_each_link_once_in_order() {
        let inbox = AddInbox::default();
        inbox.push(link("https://example.test/a.zip"));
        inbox.push(link("https://example.test/b.zip"));
        assert_eq!(inbox.next(false).unwrap().url, "https://example.test/a.zip");
        // A's box is open, perhaps with a name the user typed: B waits.
        assert!(inbox.next(true).is_none());
        assert!(inbox.next(true).is_none());
        // A was added or cancelled: B shows, once.
        assert!(inbox.has_waiting());
        assert_eq!(inbox.next(false).unwrap().url, "https://example.test/b.zip");
        assert!(inbox.next(false).is_none());
        assert!(!inbox.has_waiting());
    }

    #[test]
    fn a_link_arriving_during_a_manual_add_waits_for_it() {
        let inbox = AddInbox::default();
        inbox.push(link("magnet:?xt=urn:btih:0000000000000000000000000000000000000000"));
        assert!(inbox.next(true).is_none());
        assert!(inbox.next(false).unwrap().url.starts_with("magnet:?"));
    }

    #[test]
    fn five_hundred_links_from_several_threads_all_arrive_in_order() {
        // 500 is the most the extension sends in one batch.
        let inbox = Arc::new(AddInbox::default());
        let senders: Vec<_> = (0..4)
            .map(|t| {
                let inbox = inbox.clone();
                std::thread::spawn(move || {
                    for i in 0..125 {
                        inbox.push(link(&format!("https://example.test/{t}/{i}")));
                    }
                })
            })
            .collect();
        for s in senders {
            s.join().unwrap();
        }
        let mut last = [-1i32; 4];
        let mut count = 0;
        while let Some(req) = inbox.next(false) {
            let mut parts = req.url.rsplit('/');
            let i: i32 = parts.next().unwrap().parse().unwrap();
            let t: usize = parts.next().unwrap().parse().unwrap();
            assert!(i > last[t], "links from one sender came out of order");
            last[t] = i;
            count += 1;
        }
        assert_eq!(count, 500);
    }
}
