//! Files and text dragged onto the bar from other programs.
use crate::win::{push, Ev};
use lunet_platform::clipboard;
use lunet_platform::util::hwnd;
use std::cell::Cell;
use std::sync::atomic::Ordering::Relaxed;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;

thread_local! { pub static ACCEPT_IMAGES:Cell<bool> = const {Cell::new(false)}; }
#[implement(IDropTarget)]
struct Target {
    win: isize,
    /// Whether there is anything we can keep in what is being dragged.
    good: Cell<bool>,
    files: Cell<bool>,
    /// Draws the dragged picture under the pointer, as Explorer does.
    helper: Option<IDropTargetHelper>,
}

fn format(cf: CLIPBOARD_FORMAT) -> FORMATETC {
    FORMATETC { cfFormat: cf.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}
pub(crate) fn files(d: &IDataObject) -> Vec<String> {
    unsafe {
        let Ok(mut m) = d.GetData(&format(CF_HDROP)) else { return vec![] };
        let v = if m.tymed == TYMED_HGLOBAL.0 as u32 { clipboard::dropped(HDROP(m.u.hGlobal.0)) } else { vec![] };
        ReleaseStgMedium(&mut m);
        v
    }
}
fn text(d: &IDataObject) -> Option<String> {
    unsafe {
        let mut m = d.GetData(&format(CF_UNICODETEXT)).ok()?;
        let s = if m.tymed == TYMED_HGLOBAL.0 as u32 { clipboard::text_in(m.u.hGlobal) } else { None };
        ReleaseStgMedium(&mut m);
        s
    }
}

fn png_format()->CLIPBOARD_FORMAT{
    CLIPBOARD_FORMAT(unsafe{windows::Win32::System::DataExchange::RegisterClipboardFormatW(w!("PNG"))} as u16)
}
// Chromium also exposes a dragged image as a virtual file stream.
fn contents_format()->FORMATETC{
    let cf=CLIPBOARD_FORMAT(unsafe{windows::Win32::System::DataExchange::RegisterClipboardFormatW(w!("FileContents"))} as u16);
    let mut fmt=format(cf);
    fmt.lindex=0;
    fmt.tymed=TYMED_ISTREAM.0 as u32;
    fmt
}
fn virtual_picture(d:&IDataObject)->Option<clipboard::Clip>{
    unsafe{
        let fmt=contents_format();
        let mut medium=d.GetData(&fmt).ok()?;
        let result=(||{
            if medium.tymed!=TYMED_ISTREAM.0 as u32{return None;}
            let stream=medium.u.pstm.as_ref()?;
            let mut data=Vec::new();
            let mut chunk=[0u8;32768];
            loop {
                let mut n=0;
                stream.Read(chunk.as_mut_ptr().cast(),chunk.len() as u32,Some(&mut n)).ok().ok()?;
                if n==0{break}
                if data.len()+n as usize>32*1024*1024{return None;}
                data.extend_from_slice(&chunk[..n as usize]);
                if data.len()==n as usize && ![b"\x89PNG".as_slice(),b"\xff\xd8\xff",b"GIF8",b"RIFF",b"BM"].iter().any(|m|data.starts_with(m)){return None;}
            }
            lunet_platform::image::decode(&data,8192).ok().map(clipboard::Clip::Image)
        })();
        ReleaseStgMedium(&mut medium);
        result
    }
}
fn picture(d:&IDataObject)->Option<clipboard::Clip>{
    use windows::Win32::System::Memory::*;
    unsafe{
        for cf in [png_format(),CF_DIBV5,CF_DIB] {
            let Ok(mut m)=d.GetData(&format(cf)) else{continue};
            let bytes=if m.tymed==TYMED_HGLOBAL.0 as u32{
                let h=m.u.hGlobal;
                let size=GlobalSize(h);
                if size>0 && size<=32*1024*1024 {
                    let p=GlobalLock(h);
                    if !p.is_null(){
                        let bytes=std::slice::from_raw_parts(p.cast::<u8>(),size).to_vec();
                        let _=GlobalUnlock(h);
                        Some(bytes)
                    }else{None}
                }else{None}
            }else{None};
            ReleaseStgMedium(&mut m);
            if let Some(b)=bytes{
                if cf==CF_DIB || cf==CF_DIBV5 {
                    if let Some(p)=clipboard::dib(&b){return Some(clipboard::Clip::Image(p));}
                }else if b.starts_with(b"\x89PNG\r\n\x1a\n"){return Some(clipboard::Clip::Png(b));}
            }
        }
    }
    virtual_picture(d)
}
impl Target {
    fn effect(&self) -> DROPEFFECT {
        if self.good.get() {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        }
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let ok = !crate::take::OURS.load(Relaxed) && d.as_ref().is_some_and(|d| [CF_HDROP, CF_UNICODETEXT].iter().any(|f| d.QueryGetData(&format(*f)).is_ok())
                || ACCEPT_IMAGES.get() && (d.QueryGetData(&contents_format()).is_ok() || [CF_DIB,CF_DIBV5,png_format()].iter().any(|f| d.QueryGetData(&format(*f)).is_ok())));
            self.good.set(ok);
            self.files.set(ok && d.as_ref().is_some_and(|d|d.QueryGetData(&format(CF_HDROP)).is_ok()));
            *out = self.effect();
            if let (Some(h), Some(d)) = (&self.helper, d.as_ref()) {
                let _ = h.DragEnter(hwnd(self.win), d, &POINT { x: pt.x, y: pt.y }, self.effect());
            }
        }
        push(Ev::Drag(self.win, Some((pt.x, pt.y)),self.files.get()));
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *out = self.effect();
            if let Some(h) = &self.helper {
                let _ = h.DragOver(&POINT { x: pt.x, y: pt.y }, self.effect());
            }
        }
        push(Ev::Drag(self.win, Some((pt.x, pt.y)),self.files.get()));
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        push(Ev::Drag(self.win, None,false));
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, pt: &POINTL, out: *mut DROPEFFECT) -> Result<()> {
        push(Ev::Drag(self.win,None,false));
        unsafe { *out = self.effect() };
        if let Some(d) = d.as_ref().filter(|_| self.good.get()) {
            if let Some(h) = &self.helper {
                unsafe {
                    let _ = h.Drop(d, &POINT { x: pt.x, y: pt.y }, self.effect());
                }
            }
            let f = files(d);
            let t = if f.is_empty() { text(d) } else { None };
            let pic=if f.is_empty() && ACCEPT_IMAGES.get(){picture(d)}else{None};
            push(Ev::Drop(self.win, f, t,pt.x,pt.y,pic));
        }
        Ok(())
    }
}

/// Let things be dropped on a window.
pub fn accept(win: isize) {
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let t: IDropTarget = Target { win, good: Cell::new(false), files:Cell::new(false), helper }.into();
        let _ = RegisterDragDrop(hwnd(win), &t);
    }
}
pub fn refuse(win: isize) {
    unsafe {
        let _ = RevokeDragDrop(hwnd(win));
    }
}

#[test]
fn browser_png_and_virtual_stream_use_real_ole(){
    unsafe {
        OleInitialize(None).unwrap();
        {
            let bytes=std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"),"/../../docs/lunet/player.png")).unwrap();
            let raw=bytes.chunks(2).map(|p|u16::from_le_bytes([p[0],p.get(1).copied().unwrap_or(0)])).collect::<Vec<_>>();
            let d=crate::take::data_object(png_format(),&raw).unwrap();
            let Some(clipboard::Clip::Png(p))=picture(&d) else{panic!("PNG")};
            let expected=lunet_platform::image::decode(&p,8192).unwrap();
            let d=crate::take::data_object(CF_UNICODETEXT,&[65,0]).unwrap();
            let stream=SHCreateMemStream(Some(&bytes)).unwrap();
            let m=STGMEDIUM{tymed:TYMED_ISTREAM.0 as u32,u:STGMEDIUM_0{pstm:std::mem::ManuallyDrop::new(Some(stream))},..Default::default()};
            d.SetData(&contents_format(),&m,true).unwrap();
            let Some(clipboard::Clip::Image(pic))=picture(&d) else{panic!("stream")};
            assert!(expected==pic);
        }
        OleUninitialize();
    }
}
