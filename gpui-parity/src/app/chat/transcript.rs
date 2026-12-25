//! A single variable-height list owns the scroll position. Its items are
//! bounded slices of a message, never separate nested scroll views.
use super::*;
use crate::app::markdown::{MAX_RENDERED_LINE_BYTES as PAGE, Reading};
use std::{cell::RefCell, collections::VecDeque, ops::Range};

#[derive(Default)]
pub(in crate::app) struct Transcript {
    ends: RefCell<Vec<usize>>,
    large: VecDeque<Parsed>,
    pending: Option<Job>,
}

struct Job {
    index: usize,
    cancel: Arc<AtomicBool>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct Parsed {
    index: usize,
    data: Option<Arc<Reading>>,
    bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct Fragment {
    pub message: usize,
    pub part: usize,
    pub count: usize,
}

impl Fragment {
    pub fn offset(&self, source: &str) -> usize {
        source.floor_char_boundary(self.part * PAGE)
    }

    pub fn raw<'a>(&self, source: &'a str) -> &'a str {
        let start = self.offset(source);
        let end = source.floor_char_boundary(((self.part + 1) * PAGE).min(source.len()));
        &source[start..end]
    }

    pub fn lines(&self, data: &Reading) -> Range<usize> {
        if self.count == 1 {
            return 0..data.lines.len();
        }
        let start = self.part.checked_sub(1).map_or(0, |i| data.chunks[i]);
        start..data.chunks[self.part]
    }
}

impl Transcript {
    fn range(&self, index: usize) -> Option<Range<usize>> {
        let ends = self.ends.borrow();
        let end = *ends.get(index)?;
        Some(index.checked_sub(1).map_or(0, |i| ends[i])..end)
    }

    fn locate(&self, row: usize) -> Option<Fragment> {
        let message = self.ends.borrow().partition_point(|&end| end <= row);
        let range = self.range(message)?;
        Some(Fragment {
            message,
            part: row - range.start,
            count: range.len(),
        })
    }

    // Splice only changed messages. Adjust a paused reader's anchor when
    // the raw byte slices are replaced by the parsed block/line index.
    fn sync(&self, log: &gpui::ListState, counts: Vec<usize>) {
        let mut ends = self.ends.borrow_mut();
        // New batches need just one sum-tree splice, even for thousands of rows.
        let common = ends.len().min(counts.len());
        let (mut old_start, mut start) = (0, 0);
        for (i, count) in counts[..common].iter().copied().enumerate() {
            let old_end = ends.get(i).copied().unwrap_or(old_start);
            let old = old_end - old_start;
            if old != count {
                let anchor = log.logical_scroll_top();
                let paused_here =
                    !log.is_following_tail() && (start..start + old).contains(&anchor.item_ix);
                log.splice(start..start + old, count);
                if paused_here {
                    log.scroll_to(gpui::ListOffset {
                        item_ix: start + (anchor.item_ix - start) * count / old,
                        ..anchor
                    });
                }
            }
            old_start = old_end;
            start += count;
            ends[i] = start;
        }
        ends.truncate(common);
        let before_tail = start;
        for &count in &counts[common..] {
            start += count;
            ends.push(start);
        }
        if start != log.item_count() {
            log.splice(before_tail..log.item_count(), start - before_tail);
        }
    }
    pub(super) fn retain_unchanged(
        &mut self,
        previous: &[(String, String)],
        current: &[(String, String)],
        parts: &std::collections::BTreeMap<usize, crate::app::inspector::Parts>,
    ) {
        let unchanged = |i: usize| {
            current
                .get(i)
                .is_some_and(|row| previous.get(i) == Some(row))
                && !parts.contains_key(&i)
        };
        self.large.retain(|e| unchanged(e.index));
        if self
            .pending
            .as_ref()
            .is_some_and(|job| !unchanged(job.index))
        {
            self.pending = None;
        }
    }

    pub(super) fn clear(&mut self) {
        self.pending = None;
        self.large.clear();
        self.ends.get_mut().clear();
    }

    pub(super) fn remove_prefix(&mut self, n: usize, log: Option<&gpui::ListState>) {
        // Re-key surviving parsed replies without reparsing them at the
        // history budget. An in-flight job still carries the old index.
        self.pending = None;
        self.large.retain_mut(|entry| {
            if entry.index < n {
                return false;
            }
            entry.index -= n;
            true
        });
        let ends = self.ends.get_mut();
        if !ends.is_empty() {
            let count = ends.drain(..n.min(ends.len())).next_back().unwrap();
            for end in ends {
                *end -= count;
            }
            if let Some(log) = log {
                log.splice(0..count, 0);
            }
        }
    }

    pub(in crate::app) fn invalidate(&mut self, index: usize) {
        if self.pending.as_ref().is_some_and(|job| job.index == index) {
            self.pending = None;
        }
        self.large.retain(|entry| entry.index != index);
    }

    pub(in crate::app) fn rendered(&self, index: usize) -> Option<Arc<Reading>> {
        self.large
            .iter()
            .find(|entry| entry.index == index)?
            .data
            .clone()
    }

    pub(in crate::app) fn parsed(&mut self, index: usize) -> Option<Option<Arc<Reading>>> {
        let i = self.large.iter().position(|entry| entry.index == index)?;
        let entry = self.large.remove(i)?;
        let data = entry.data.clone();
        self.large.push_back(entry);
        Some(data)
    }

    pub(in crate::app) fn begin(&mut self, index: usize) -> Option<Arc<AtomicBool>> {
        if self.pending.is_some() {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.pending = Some(Job {
            index,
            cancel: cancel.clone(),
        });
        Some(cancel)
    }
}

impl Chat {
    pub(in crate::app) fn message_body(&self, i: usize) -> &str {
        let text = &self.messages[i].1;
        if let Some(parts) = self
            .source_parts
            .get(&i)
            .filter(|p| !p.images.is_empty() || !p.local_images.is_empty())
        {
            text.strip_prefix(&format!(
                "[{} 张图片] ",
                parts.images.len() + parts.local_images.len()
            ))
            .unwrap_or(text)
        } else {
            text
        }
    }

    pub(in crate::app) fn finish_markdown(
        &mut self,
        index: usize,
        request: &Arc<AtomicBool>,
        data: Option<Arc<Reading>>,
        cost: usize,
    ) -> bool {
        if !self
            .transcript
            .pending
            .as_ref()
            .is_some_and(|job| job.index == index && Arc::ptr_eq(request, &job.cancel))
        {
            return false;
        }
        self.transcript.pending = None;
        // Keep a negative result as well. A pathological document must not
        // spawn another parser on every frame, or prevent access to its text.
        let (data, bytes) = if cost > MARKDOWN_CACHE_BYTES {
            (None, 0)
        } else {
            (data, cost)
        };
        let mut total: usize = self.transcript.large.iter().map(|entry| entry.bytes).sum();
        while total + bytes > MARKDOWN_CACHE_BYTES {
            let Some(evicted) = self.transcript.large.pop_front() else {
                break;
            };
            total -= evicted.bytes;
            self.remeasure_message(evicted.index);
        }
        self.transcript
            .large
            .push_back(Parsed { index, data, bytes });
        self.remeasure_message(index);
        true
    }

    pub(in crate::app) fn remeasure_message(&self, index: usize) {
        if let Some(log) = self.log.get()
            && let Some(range) = self.transcript.range(index)
        {
            log.remeasure_items(range);
        }
    }

    pub(in crate::app) fn fragment(&self, row: usize) -> Option<Fragment> {
        self.transcript.locate(row)
    }

    pub(in crate::app) fn jump_to_start(&mut self) {
        // Disable tail following before changing the anchor. Keeping Tail
        // enabled lets a later row measurement pull the reader back down.
        self.follow_output(false);
        let log = self.transcript_list();
        log.scroll_to(gpui::ListOffset {
            item_ix: 0,
            offset_in_item: gpui::px(0.),
        });
    }

    pub(in crate::app) fn transcript_list(&self) -> gpui::ListState {
        let log = self.log.get_or_init(|| {
            let log = gpui::ListState::new(0, gpui::ListAlignment::Top, gpui::px(120.));
            if !self.paused {
                log.set_follow_mode(gpui::FollowMode::Tail);
            }
            log
        });
        let mut counts: Vec<_> = self
            .messages
            .iter()
            .enumerate()
            .map(|(index, (_, text))| {
                if text.len() <= PAGE || self.work.contains_key(&index) {
                    1
                } else {
                    self.message_body(index).len().div_ceil(PAGE).max(1)
                }
            })
            .collect();
        for entry in &self.transcript.large {
            if let Some(data) = &entry.data {
                counts[entry.index] = data.chunks.len();
            }
        }
        self.transcript.sync(log, counts);
        log.clone()
    }
}
