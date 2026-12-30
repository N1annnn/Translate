use crate::{config::Settings, engine::LiveState};
use serde::Serialize;
use std::{path::PathBuf, sync::{Arc, Mutex}};

/// Windows 字幕只建立原生視窗，不啟動第二個 Flutter engine。
#[derive(Serialize)]
pub struct OverlayInfo { pub handle:u64, pub visible:bool, pub bounds:Vec<i32>, pub renderer:&'static str }

/// 完成譯文不被持續的新原文遮住；第一段尚無譯文時才顯示原文預覽。
pub fn subtitle_caption(live:&LiveState)->Option<crate::text::Caption>{
    if let Some(mut draft)=live.translation_preview.clone().filter(|c|!c.translation.is_empty()) {draft.translation=format!("暫譯：{}",draft.translation);return Some(draft);}
    live.captions.back().cloned().or_else(||live.preview.clone())
}

#[cfg(target_os="windows")]
mod windows {
    use super::*;
    use crate::text::Caption;
    use std::{panic::{catch_unwind,AssertUnwindSafe}, sync::{atomic::{AtomicBool,AtomicUsize,Ordering},mpsc::sync_channel}, thread::{self,JoinHandle}, time::{Duration,Instant}};
    use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW, UI::{HiDpi::{GetDpiForSystem,GetDpiForWindow},WindowsAndMessaging::*}};

    fn wide(value:&str)->Vec<u16>{value.encode_utf16().chain(Some(0)).collect()}
    fn error(action:&str)->String{format!("原生字幕{action}失敗（Windows {}）",unsafe{GetLastError()})}

    /// 字幕執行緒獨有的視窗狀態；音訊與翻譯僅透過共用資料快照接入。
    struct WindowState {
        root:PathBuf, settings:Arc<Mutex<Settings>>, live:Arc<Mutex<LiveState>>,
        previous_config:String, key:String, updated:Instant, previous_size:(i32,i32), desired_bounds:Vec<f64>,
    }

    /// 所有 Win32 訊息、繪圖與視窗資源都在專用執行緒管理。
    pub struct Overlay { handle:Arc<AtomicUsize>, cancelled:Arc<AtomicBool>, worker:Option<JoinHandle<()>> }
    impl Overlay {
        pub fn start(root:PathBuf,settings:Arc<Mutex<Settings>>,live:Arc<Mutex<LiveState>>)->Result<Self,String>{
            let handle=Arc::new(AtomicUsize::new(0));let output=handle.clone();let cancelled=Arc::new(AtomicBool::new(false));let pending_cancel=cancelled.clone();let(tx,rx)=sync_channel(1);
            let worker=thread::Builder::new().name("Native subtitle window".into()).spawn(move||{
                let result=catch_unwind(AssertUnwindSafe(||unsafe{
                    let instance=GetModuleHandleW(std::ptr::null());let class=wide("LiveCaptionNativeOverlay");
                    let description=WNDCLASSW{lpfnWndProc:Some(window_proc),hInstance:instance,lpszClassName:class.as_ptr(),hCursor:LoadCursorW(std::ptr::null_mut(),IDC_ARROW),..std::mem::zeroed()};
                    RegisterClassW(&description);
                    let mut state=Box::new(WindowState{root,settings,live,previous_config:String::new(),key:String::new(),updated:Instant::now(),previous_size:(0,0),desired_bounds:Vec::new()});
                    let config=state.settings.lock().unwrap_or_else(|e|e.into_inner()).clone();let bounds=initial_bounds(&config);
                    let window=CreateWindowExW(WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE|WS_EX_LAYERED,class.as_ptr(),wide("LiveCaption AI 字幕").as_ptr(),WS_POPUP|WS_THICKFRAME,bounds[0],bounds[1],bounds[2],bounds[3],std::ptr::null_mut(),std::ptr::null_mut(),instance,(&mut *state as *mut WindowState).cast());
                    if window.is_null(){let _=tx.send(Err(error("建立")));return;}
                    output.store(window as usize,Ordering::Release);
                    if pending_cancel.load(Ordering::Acquire){DestroyWindow(window);output.store(0,Ordering::Release);return;}
                    SetTimer(window,1,100,None);
                    let _=tx.send(Ok(()));let mut message=std::mem::zeroed();
                    while GetMessageW(&mut message,std::ptr::null_mut(),0,0)>0 {TranslateMessage(&message);DispatchMessageW(&message);}
                    output.store(0,Ordering::Release);
                }));
                if result.is_err(){output.store(0,Ordering::Release);}
            }).map_err(|_|"無法建立原生字幕執行緒")?;
            match rx.recv_timeout(Duration::from_secs(3)){
                Ok(Ok(()))=>Ok(Self{handle,cancelled,worker:Some(worker)}),
                result=>{let mut overlay=Self{handle,cancelled,worker:Some(worker)};overlay.close();Err(match result{Ok(Err(error))=>error,_=>"原生字幕初始化未完成".into()})}
            }
        }
        pub fn exists(&self)->bool{let handle=self.handle.load(Ordering::Acquire) as HWND;!handle.is_null()&&unsafe{IsWindow(handle)!=0}}
        pub fn info(&self)->Result<OverlayInfo,String>{
            let handle=self.handle.load(Ordering::Acquire) as HWND;if !self.exists(){return Err("字幕視窗已關閉".into());}
            unsafe{let mut bounds=std::mem::zeroed();if GetWindowRect(handle,&mut bounds)==0{return Err(error("讀取位置"));}
                Ok(OverlayInfo{handle:handle as usize as u64,visible:IsWindowVisible(handle)!=0,bounds:vec![bounds.left,bounds.top,bounds.right-bounds.left,bounds.bottom-bounds.top],renderer:"Win32 GDI"})}
        }
        pub fn hide(&self){let handle=self.handle.load(Ordering::Acquire) as HWND;if !handle.is_null(){unsafe{ShowWindow(handle,SW_HIDE);}}}
        pub fn close(&mut self){self.cancelled.store(true,Ordering::Release);let handle=self.handle.load(Ordering::Acquire) as HWND;if !handle.is_null(){unsafe{PostMessageW(handle,WM_CLOSE,0,0);}}if let Some(worker)=self.worker.take(){let _=worker.join();}}
    }
    impl Drop for Overlay{fn drop(&mut self){self.close();}}

    fn initial_bounds(settings:&Settings)->[i32;4]{
        if settings.overlay_bounds.len()==4{return[settings.overlay_bounds[0].clamp(-32000.0,32000.0) as i32,settings.overlay_bounds[1].clamp(-32000.0,32000.0) as i32,settings.overlay_bounds[2].clamp(300.0,4096.0) as i32,settings.overlay_bounds[3].clamp(90.0,2048.0) as i32];}
        unsafe{let mut area:RECT=std::mem::zeroed();SystemParametersInfoW(SPI_GETWORKAREA,0,(&mut area as *mut RECT).cast(),0);let scale=(GetDpiForSystem() as f64/96.0).max(1.0);let width=(960.0*scale) as i32;let height=(180.0*scale) as i32;[(area.left+area.right-width)/2,area.bottom-height-(40.0*scale) as i32,width,height]}
    }

    /// 背景錯誤不能跨 extern system 邊界 unwind，亦不關閉主應用程式。
    unsafe extern "system" fn window_proc(window:HWND,message:u32,wparam:WPARAM,lparam:LPARAM)->LRESULT{
        catch_unwind(AssertUnwindSafe(||unsafe{handle_message(window,message,wparam,lparam)})).unwrap_or(0)
    }
    unsafe fn handle_message(window:HWND,message:u32,wparam:WPARAM,lparam:LPARAM)->LRESULT{
        if message==WM_NCCREATE {let create=&*(lparam as *const CREATESTRUCTW);SetWindowLongPtrW(window,GWLP_USERDATA,create.lpCreateParams as isize);}
        let state=GetWindowLongPtrW(window,GWLP_USERDATA) as *mut WindowState;
        match message{
            WM_TIMER if !state.is_null()=>{tick(window,&mut *state);0},
            WM_NCHITTEST if !state.is_null()=>{
                let config=(*state).settings.lock().unwrap_or_else(|e|e.into_inner()).clone();
                if config.click_through{return HTTRANSPARENT as isize;}
                let hit=DefWindowProcW(window,message,wparam,lparam);if hit==HTCLIENT as isize&&!config.overlay_locked{HTCAPTION as isize}else{hit}
            },
            WM_EXITSIZEMOVE if !state.is_null()=>{
                let mut bounds=std::mem::zeroed();if GetWindowRect(window,&mut bounds)!=0{
                    let mut config=(*state).settings.lock().unwrap_or_else(|e|e.into_inner());
                    config.overlay_bounds=vec![bounds.left as f64,bounds.top as f64,(bounds.right-bounds.left) as f64,(bounds.bottom-bounds.top) as f64];
                    (*state).desired_bounds=config.overlay_bounds.clone();let _=config.save(&(*state).root);
                }0
            },
            WM_GETMINMAXINFO=>{let limits=&mut*(lparam as *mut MINMAXINFO);limits.ptMinTrackSize=POINT{x:300,y:90};limits.ptMaxTrackSize=POINT{x:4096,y:2048};0},
            WM_CLOSE=>{DestroyWindow(window);0},
            WM_DESTROY=>{KillTimer(window,1);PostQuitMessage(0);0},
            _=>DefWindowProcW(window,message,wparam,lparam)
        }
    }

    unsafe fn tick(window:HWND,state:&mut WindowState){
        let config=state.settings.lock().unwrap_or_else(|e|e.into_inner()).clone();
        let(running,caption)={let live=state.live.lock().unwrap_or_else(|e|e.into_inner());(live.running,super::subtitle_caption(&live))};
        let fingerprint=serde_json::to_string(&config).unwrap_or_default();let changed=fingerprint!=state.previous_config;
        if changed{
            if config.overlay_bounds!=state.desired_bounds{let b=initial_bounds(&config);SetWindowPos(window,HWND_TOPMOST,b[0],b[1],b[2],b[3],SWP_NOACTIVATE);state.desired_bounds=config.overlay_bounds.clone();}
            let style=WS_POPUP|if config.overlay_locked||config.click_through{0}else{WS_THICKFRAME};SetWindowLongPtrW(window,GWL_STYLE,style as isize);
            let _=crate::overlay::configure(config.click_through,Some(window as usize as u64));state.previous_config=fingerprint;
        }
        if !running||!config.overlay_enabled {ShowWindow(window,SW_HIDE);state.key.clear();return;}
        let Some(caption)=caption else{ShowWindow(window,SW_HIDE);return;};
        let key=format!("{}:{}:{}",caption.session_id,caption.sequence,caption.translation);let fresh=key!=state.key;
        if fresh{state.key=key;state.updated=Instant::now();}
        if state.updated.elapsed().as_secs_f64()>config.subtitle_seconds{ShowWindow(window,SW_HIDE);return;}
        let mut bounds=std::mem::zeroed();GetWindowRect(window,&mut bounds);let size=(bounds.right-bounds.left,bounds.bottom-bounds.top);
        if fresh||changed||size!=state.previous_size{
            if render(window,&config,&caption).is_ok(){state.previous_size=size;}else{ShowWindow(window,SW_HIDE);return;}
        }
        if IsWindowVisible(window)==0{ShowWindow(window,SW_SHOWNOACTIVATE);}
    }

    fn color(value:&str,fallback:u32)->u32{u32::from_str_radix(value.trim_start_matches('#'),16).unwrap_or(fallback)}
    fn color_ref(rgb:u32)->u32{(rgb&0xff)<<16|(rgb&0xff00)|(rgb>>16&0xff)}

    /// 只在字幕、設定或尺寸改變時重繪；GDI 物件每次成對釋放。
    unsafe fn render(window:HWND,settings:&Settings,caption:&Caption)->Result<(),String>{
        let mut bounds:RECT=std::mem::zeroed();if GetWindowRect(window,&mut bounds)==0{return Err(error("讀取尺寸"));}
        let width=(bounds.right-bounds.left).clamp(1,4096);let height=(bounds.bottom-bounds.top).clamp(1,2048);
        let screen=GetDC(std::ptr::null_mut());let dc=CreateCompatibleDC(screen);
        if screen.is_null()||dc.is_null(){if !dc.is_null(){DeleteDC(dc);}if !screen.is_null(){ReleaseDC(std::ptr::null_mut(),screen);}return Err(error("建立繪圖資源"));}
        let bitmap_info=BITMAPINFO{bmiHeader:BITMAPINFOHEADER{biSize:std::mem::size_of::<BITMAPINFOHEADER>() as u32,biWidth:width,biHeight:-height,biPlanes:1,biBitCount:32,biCompression:BI_RGB,..std::mem::zeroed()},..std::mem::zeroed()};
        let mut pixels=std::ptr::null_mut();let bitmap=CreateDIBSection(screen,&bitmap_info,DIB_RGB_COLORS,&mut pixels,std::ptr::null_mut(),0);
        if bitmap.is_null(){DeleteDC(dc);ReleaseDC(std::ptr::null_mut(),screen);return Err(error("建立字幕影像"));}
        let previous_bitmap=SelectObject(dc,bitmap as HGDIOBJ);
        {let buffer=std::slice::from_raw_parts_mut(pixels as *mut u32,width as usize*height as usize);buffer.fill(0);}
        SetBkMode(dc,TRANSPARENT as i32);
        let scale=(GetDpiForWindow(window) as f64/96.0).max(1.0);let padding=(16.0*scale) as i32;
        let source_height=if settings.bilingual{((height-padding*2) as f64*0.4) as i32}else{0};
        let font_name=wide(if settings.font_family.trim().is_empty(){"Microsoft JhengHei UI"}else{&settings.font_family});
        let draw=|value:&str,size:f64,rgb:u32,top:i32,bottom:i32|{
            let font=CreateFontW(-(size*scale).round() as i32,0,0,0,FW_NORMAL as i32,0,0,0,DEFAULT_CHARSET as u32,OUT_DEFAULT_PRECIS as u32,CLIP_DEFAULT_PRECIS as u32,ANTIALIASED_QUALITY as u32,DEFAULT_PITCH as u32,font_name.as_ptr());
            let previous=SelectObject(dc,font as HGDIOBJ);SetTextColor(dc,color_ref(rgb));
            let maximum=(size*scale*1.35*settings.subtitle_lines as f64).ceil() as i32;
            let mut area=RECT{left:padding,top,right:(width-padding).max(padding+1),bottom:bottom.min(top+maximum).max(top+1)};let text=wide(value);
            let flags=DT_CENTER|DT_NOPREFIX|DT_END_ELLIPSIS|if settings.subtitle_lines==1{DT_SINGLELINE}else{DT_WORDBREAK};
            let mut shadow=area;shadow.left+=1;shadow.right+=1;shadow.top+=1;shadow.bottom+=1;
            SetTextColor(dc,color_ref(0x010101));DrawTextW(dc,text.as_ptr(),(text.len()-1) as i32,&mut shadow,flags);
            SetTextColor(dc,color_ref(rgb));DrawTextW(dc,text.as_ptr(),(text.len()-1) as i32,&mut area,flags);
            SelectObject(dc,previous);if !font.is_null(){DeleteObject(font as HGDIOBJ);}
        };
        if settings.bilingual{draw(&caption.source,settings.source_font_size,color(&settings.source_color,0xB8C7DF),padding,padding+source_height);}
        draw(if caption.translation.is_empty(){"翻譯中…"}else{&caption.translation},settings.font_size,color(&settings.text_color,0xFFFFFF),padding+source_height,height-padding);
        // 黑底半透明，文字保留可見度；不儲存字幕影像或原始音訊。
        let background=(settings.background_opacity*255.0).round() as u32;
        let buffer=std::slice::from_raw_parts_mut(pixels as *mut u32,width as usize*height as usize);
        for pixel in buffer.iter_mut(){let rgb=*pixel&0xffffff;*pixel=rgb|if rgb==0{background<<24}else{0xff000000};}
        let size=SIZE{cx:width,cy:height};let origin=POINT{x:0,y:0};let destination=POINT{x:bounds.left,y:bounds.top};let blend=BLENDFUNCTION{BlendOp:AC_SRC_OVER as u8,BlendFlags:0,SourceConstantAlpha:255,AlphaFormat:AC_SRC_ALPHA as u8};
        let success=UpdateLayeredWindow(window,screen,&destination,&size,dc,&origin,0,&blend,ULW_ALPHA);
        SelectObject(dc,previous_bitmap);DeleteObject(bitmap as HGDIOBJ);DeleteDC(dc);ReleaseDC(std::ptr::null_mut(),screen);
        if success==0{Err(error("更新字幕"))}else{Ok(())}
    }

    #[cfg(test)]
    mod tests{
        use super::*;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess,GetGuiResources,GR_GDIOBJECTS};
        /// 真正繪製測試文字於隱藏視窗並驗證 GDI 釋放；不冒充辨識結果或擷取音訊。
        #[test]
        #[ignore="需明確執行的 Windows 原生繪圖整合測試"]
        fn native_overlay_renders_hidden_and_releases_resources(){
            let root=std::env::current_dir().unwrap().join("../../artifacts/native-overlay-tests");std::fs::create_dir_all(&root).unwrap();
            let settings=Settings::default();let shared=Arc::new(Mutex::new(LiveState::default()));
            let mut overlay=Overlay::start(root,Arc::new(Mutex::new(settings.clone())),shared).unwrap();let info=overlay.info().unwrap();let window=info.handle as usize as HWND;
            let caption=Caption{session_id:"ui-fixture".into(),sequence:1,start_seconds:0.0,end_seconds:1.0,source:"Native overlay rendering fixture".into(),translation:"原生字幕繪圖測試（非辨識結果）".into(),language:"en".into(),speech_model:"ui-fixture".into(),translation_model:"ui-fixture".into(),speech_ms:0.0,translation_ms:0.0,end_to_end_ms:0.0,source_device:"ui-fixture".into()};
            unsafe{
                render(window,&settings,&caption).unwrap();let before=GetGuiResources(GetCurrentProcess(),GR_GDIOBJECTS);
                for _ in 0..30{render(window,&settings,&caption).unwrap();}
                let after=GetGuiResources(GetCurrentProcess(),GR_GDIOBJECTS);assert!(after<=before+2,"GDI resource count grew: {before} -> {after}");
            }
            assert!(!overlay.info().unwrap().visible);overlay.close();assert!(!overlay.exists());
        }
    }
}

#[cfg(target_os="windows")]
pub use windows::Overlay;

#[cfg(not(target_os="windows"))]
pub struct Overlay;
#[cfg(not(target_os="windows"))]
impl Overlay{
    pub fn start(_:PathBuf,_:Arc<Mutex<Settings>>,_:Arc<Mutex<LiveState>>)->Result<Self,String>{Err("此平台不提供 Windows 懸浮字幕".into())}
    pub fn exists(&self)->bool{false}
    pub fn info(&self)->Result<OverlayInfo,String>{Err("此平台不提供 Windows 懸浮字幕".into())}
    pub fn hide(&self){}
}
