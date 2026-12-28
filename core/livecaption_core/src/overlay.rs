/// 只修改本程式字幕視窗的公開 Win32 樣式，不改變系統或其他應用程式。
#[cfg(target_os="windows")]
pub fn configure(click_through:bool,window_handle:Option<u64>)->Result<(),String>{
    use std::ffi::c_void;
    #[link(name="user32")]
    extern "system" {
        fn FindWindowW(class:*const u16,title:*const u16)->*mut c_void;
        fn GetWindowThreadProcessId(window:*mut c_void,pid:*mut u32)->u32;
        fn GetWindowLongPtrW(window:*mut c_void,index:i32)->isize;
        fn SetWindowLongPtrW(window:*mut c_void,index:i32,value:isize)->isize;
        fn SetWindowPos(window:*mut c_void,after:*mut c_void,x:i32,y:i32,cx:i32,cy:i32,flags:u32)->i32;
    }
    let title="LiveCaption AI 字幕".encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    unsafe{
        let handle=window_handle.map(|h|h as usize as *mut c_void).unwrap_or_else(||FindWindowW(std::ptr::null(),title.as_ptr()));if handle.is_null(){return Err("字幕視窗尚未建立".into());}
        let mut pid=0;GetWindowThreadProcessId(handle,&mut pid);if pid!=std::process::id(){return Err("字幕視窗不屬於目前程式".into());}
        let mut style=GetWindowLongPtrW(handle,-20)|0x08000000|0x80;
        if click_through{style|=0x20;}else{style&=!0x20;}
        SetWindowLongPtrW(handle,-20,style);SetWindowPos(handle,std::ptr::null_mut(),0,0,0,0,0x37);
    }
    Ok(())
}
/// iOS 不提供一般 Windows 式桌面跨 App 懸浮視窗。
#[cfg(not(target_os="windows"))]
pub fn configure(_click_through:bool,_window_handle:Option<u64>)->Result<(),String>{Err("本平台不支援 Windows 桌面字幕視窗".into())}
