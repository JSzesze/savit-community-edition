//! Quick Look draws saved Office originals inline in the Savit reader.
use crate::{
    Document, State,
    document_type::{DocumentKind, FileKind},
    native_reader_view::{Position, appkit_rect},
};
use objc2::{msg_send, msg_send_id, rc::Retained, runtime::AnyClass};
use objc2_app_kit::NSView;
use objc2_foundation::{MainThreadMarker, NSRect, NSString, NSURL};
use raw_window_handle::RawWindowHandle;
use rune::{Runtime, WindowHandle};
use std::path::{Path, PathBuf};

pub(crate) const SLOT: &str = "office-preview-slot";

#[link(name = "QuickLookUI", kind = "framework")]
unsafe extern "C" {
    #[link_name = "OBJC_CLASS_$_QLPreviewView"]
    static QUICK_LOOK_PREVIEW_VIEW: AnyClass;
}

pub(crate) fn path<'a>(state: &'a State, document: &Document) -> Option<&'a Path> {
    if !state.is_local_library()
        || state.library.trash
        || document.trashed_at.is_some()
        || state.find.open
        || state.reader.search_passage.is_some()
    {
        return None;
    }
    let expected_mime = match document.document_type().kind {
        DocumentKind::File(FileKind::Word) => crate::file_imports::WORD_MIME,
        DocumentKind::File(FileKind::Slides) => crate::file_imports::SLIDES_MIME,
        _ => return None,
    };
    let snapshot = &state.originals.entries.get(&document.id)?.snapshot;
    if snapshot.file.mime_type != expected_mime || snapshot.revision != document.sidecar_revision {
        return None;
    }
    snapshot.preview_path.as_deref().or(snapshot.local_path.as_deref())
}

pub(crate) fn sync_preview(runtime: &Runtime<State>) {
    if let Some(host) = &runtime.state.reader.office_preview_host {
        host.borrow_mut().update(runtime);
    }
}

impl State {
    pub(crate) fn close_office_preview(&mut self) {
        if let Some(host) = &self.reader.office_preview_host {
            host.borrow_mut().clear();
        }
    }
}

#[derive(Default)]
pub(crate) struct Host {
    window: Option<WindowHandle>,
    preview: Option<Preview>,
}

impl Host {
    pub(crate) fn set_window(&mut self, window: WindowHandle) {
        self.clear();
        self.window = Some(window);
    }

    pub(crate) fn clear(&mut self) {
        self.preview = None;
    }

    fn update(&mut self, runtime: &Runtime<State>) {
        let state = &runtime.state;
        let current = state
            .reader
            .selected
            .as_deref()
            .filter(|_| state.page == crate::state::Page::Library && !state.is_gallery())
            .and_then(|id| state.library.document(id))
            .and_then(|document| path(state, document));
        let Some(source) = current else {
            self.clear();
            return;
        };
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.path != source)
        {
            self.clear();
        }
        let Some(position) = Position::reader(runtime, SLOT, 80.0) else {
            if let Some(preview) = &self.preview {
                preview.clip.setHidden(true);
            }
            return;
        };
        let (Some(main_thread), Some(window)) = (MainThreadMarker::new(), self.window.clone())
        else {
            return;
        };
        let _ = window.with_raw_handle(|handle| {
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                return;
            };
            // The borrowed handle keeps the AppKit view alive while we attach the preview.
            let root = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
            if self.preview.is_none() {
                self.preview = Preview::attach(main_thread, root, source);
            }
            if let Some(preview) = self.preview.as_mut() {
                preview.position(root, position);
                preview.clip.setHidden(false);
            }
        });
    }
}

struct Preview {
    path: PathBuf,
    view: Retained<NSView>,
    clip: Retained<NSView>,
    last_frames: Option<(NSRect, NSRect)>,
}

impl Preview {
    fn attach(main_thread: MainThreadMarker, root: &NSView, path: &Path) -> Option<Self> {
        let file = NSString::from_str(path.to_str()?);
        let frame = NSRect::default();
        // QLPreviewView subclasses NSView. QuickLookUI makes NSURL conform to QLPreviewItem.
        let view: Retained<NSView> = unsafe {
            let view: Option<Retained<NSView>> =
                msg_send_id![msg_send_id![&QUICK_LOOK_PREVIEW_VIEW, alloc], initWithFrame: frame];
            view?
        };
        let clip = unsafe {
            let clip = NSView::initWithFrame(main_thread.alloc(), frame);
            clip.setWantsLayer(true);
            if let Some(layer) = clip.layer() {
                layer.setMasksToBounds(true);
            }
            let _: () = msg_send![&*view, setShouldCloseWithWindow: false];
            let _: () = msg_send![&*view, setAutostarts: true];
            clip.addSubview(&view);
            root.addSubview(&clip);
            let url = NSURL::fileURLWithPath(&file);
            let _: () = msg_send![&*view, setPreviewItem: &*url];
            clip
        };
        Some(Self {
            path: path.to_owned(),
            view,
            clip,
            last_frames: None,
        })
    }

    fn position(&mut self, root: &NSView, position: Position) {
        let [x, y, width, height] = position.full;
        let [left, top, _, _] = position.visible;
        let clip_frame = appkit_rect(root, position.visible);
        if self.last_frames.is_none_or(|(old, _)| old != clip_frame) {
            unsafe { self.clip.setFrame(clip_frame) };
        }
        let view_frame = appkit_rect(&self.clip, [x - left, y - top, width, height]);
        if self.last_frames.is_none_or(|(_, old)| old != view_frame) {
            unsafe { self.view.setFrame(view_frame) };
        }
        self.last_frames = Some((clip_frame, view_frame));
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            let _: () = msg_send![&*self.view, close];
            self.clip.removeFromSuperview();
        }
    }
}
