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

    #[test]
    fn a_cancelled_link_is_not_shown_again_and_the_burst_behind_it_keeps_its_order() {
        let inbox = AddInbox::default();
        inbox.push(link("first"));
        assert_eq!(inbox.next(false).unwrap().url, "first"); // the box opens with it
        // A "Download selected links" burst of 500 lands while that box is open.
        for i in 0..500 {
            inbox.push(link(&i.to_string()));
        }
        for _ in 0..3 {
            assert!(inbox.next(true).is_none(), "nothing replaces the open box");
        }
        // Cancel "first". After that each box is closed by Cancel or by a successful Add:
        // the inbox sees the same thing (the box closed), and the next link shows once.
        let mut shown = Vec::new();
        let mut open = false;
        for _ in 0..2000 {
            if open {
                open = false;
                continue;
            }
            match inbox.next(open) {
                Some(req) => {
                    shown.push(req.url);
                    open = true;
                }
                None => break,
            }
        }
        let want: Vec<String> = (0..500).map(|i| i.to_string()).collect();
        assert_eq!(shown, want, "each waiting link once, oldest first, never 'first' again");
        assert!(!inbox.has_waiting());
    }

    #[test]
    fn links_arriving_while_boxes_open_and_close_on_another_thread_each_show_once() {
        let inbox = Arc::new(AddInbox::default());
        let senders: Vec<_> = (0..4)
            .map(|t| {
                let inbox = inbox.clone();
                std::thread::spawn(move || {
                    for i in 0..250 {
                        inbox.push(link(&format!("{t}/{i}")));
                        if i % 7 == 0 {
                            std::thread::yield_now();
                        }
                    }
                })
            })
            .collect();
        // The window thread drains at the same time: open, a few ticks while open, close.
        let mut last = [-1i64; 4];
        let mut count = 0;
        let mut spins = 0u64;
        while count < 1000 {
            spins += 1;
            assert!(spins < 50_000_000, "links went missing: {count} of 1000 shown");
            let Some(req) = inbox.next(false) else {
                std::thread::yield_now();
                continue;
            };
            assert!(inbox.next(true).is_none(), "a second box opened over {}", req.url);
            let (t, i) = req.url.split_once('/').unwrap();
            let (t, i): (usize, i64) = (t.parse().unwrap(), i.parse().unwrap());
            assert_eq!(i, last[t] + 1, "sender {t}: a link was skipped, repeated or reordered");
            last[t] = i;
            count += 1;
        }
        for s in senders {
            s.join().unwrap();
        }
        assert!(inbox.next(false).is_none(), "a link showed twice or appeared from nowhere");
        assert_eq!(last, [249; 4]);
    }
}
