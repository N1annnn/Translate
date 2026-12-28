use std::{collections::VecDeque, sync::{Condvar, Mutex}, time::Duration};

/// 即時工作只取最新待辦；過載時捨棄舊工作，避免持續播放幾十秒前的字幕。
pub struct LatestQueue<T> {
    inner: Mutex<Inner<T>>,
    available: Condvar,
    capacity: usize,
}

struct Inner<T> { items: VecDeque<T>, dropped: usize, closed: bool }

impl<T> LatestQueue<T> {
    /// 容量只限制等待中的工作，已在推論的工作不會被重複執行。
    pub fn new(capacity: usize) -> Self {
        Self { inner: Mutex::new(Inner { items: VecDeque::new(), dropped: 0, closed: false }), available: Condvar::new(), capacity: capacity.max(1) }
    }

    /// 不阻塞音訊執行緒，滿載時先移除最舊片段。
    pub fn push(&self, item: T) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.closed { return; }
        if inner.items.len() == self.capacity { inner.items.pop_front(); inner.dropped += 1; }
        inner.items.push_back(item);
        self.available.notify_one();
    }

    /// 每次恢復處理時直接跟上最新片段；空佇列定時返回供取消檢查。
    pub fn latest(&self, timeout: Duration) -> Option<T> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (mut inner, _) = self.available.wait_timeout_while(inner, timeout, |s| s.items.is_empty() && !s.closed).unwrap_or_else(|e| e.into_inner());
        let result = inner.items.pop_back();
        inner.dropped += inner.items.len();
        inner.items.clear();
        result
    }

    /// 只回傳佇列統計，不將音訊或字幕寫入日誌。
    pub fn stats(&self) -> (usize, usize) {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        (inner.items.len(), inner.dropped)
    }

    /// 停止後清除待辦並喚醒所有等待者。
    pub fn close(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.closed = true; inner.items.clear(); self.available.notify_all();
    }
}
