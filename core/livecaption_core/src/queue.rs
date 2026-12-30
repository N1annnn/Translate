use std::{collections::VecDeque, sync::{Condvar, Mutex}, time::Duration};

/// 即時工作只取最新待辦；過載時捨棄舊工作，避免持續播放幾十秒前的字幕。
pub struct LatestQueue<T> {
    inner: Mutex<Inner<T>>,
    available: Condvar,
    capacity: usize,
}

struct Inner<T> { items: VecDeque<T>, dropped: usize, revisions: usize, closed: bool }

impl<T> LatestQueue<T> {
    /// 容量只限制等待中的工作，已在推論的工作不會被重複執行。
    pub fn new(capacity: usize) -> Self {
        Self { inner: Mutex::new(Inner { items: VecDeque::new(), dropped: 0, revisions: 0, closed: false }), available: Condvar::new(), capacity: capacity.max(1) }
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

    /// 定稿優先於暫稿；暫稿合併另計，避免把正常的逐步修訂誤報為語音遺失。
    pub fn push_ranked(&self,item:T,rank:impl Fn(&T)->u8){
        let mut inner=self.inner.lock().unwrap_or_else(|e|e.into_inner());if inner.closed{return;}
        if inner.items.len()==self.capacity{
            let incoming=rank(&item);let lowest=inner.items.iter().map(&rank).min().unwrap_or(0);
            if lowest>incoming{if incoming==0{inner.revisions+=1;}else{inner.dropped+=1;}return;}
            let position=inner.items.iter().position(|v|rank(v)==lowest).unwrap();inner.items.remove(position);
            if lowest==0{inner.revisions+=1;}else{inner.dropped+=1;}
        }
        inner.items.push_back(item);self.available.notify_one();
    }

    /// 先取最新定稿，保留其後較新的暫稿；落後的暫稿可直接合併。
    pub fn latest_ranked(&self,timeout:Duration,rank:impl Fn(&T)->u8)->Option<T>{
        let inner=self.inner.lock().unwrap_or_else(|e|e.into_inner());
        let (mut inner,_)=self.available.wait_timeout_while(inner,timeout,|s|s.items.is_empty()&&!s.closed).unwrap_or_else(|e|e.into_inner());
        let index=inner.items.iter().enumerate().max_by_key(|(i,v)|(rank(v),*i)).map(|(i,_)|i)?;
        let result=inner.items.remove(index);
        for _ in 0..index{if let Some(v)=inner.items.pop_front(){if rank(&v)==0{inner.revisions+=1;}else{inner.dropped+=1;}}}
        result
    }

    pub fn revisions(&self)->usize{self.inner.lock().unwrap_or_else(|e|e.into_inner()).revisions}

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
