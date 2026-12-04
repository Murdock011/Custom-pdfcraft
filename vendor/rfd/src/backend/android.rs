//! Custom PdfCraft Android patch: rfd has no Android backend. File dialogs go to a handler that
//! the Android host installs with [`set_android_handler`]; it shows the system file picker
//! (Storage Access Framework) and answers with local paths. With no handler, and for every
//! blocking (sync) dialog, the answer is "cancelled" at once: the UI thread must never wait for
//! the picker. Message dialogs answer "cancelled".

use crate::backend::{
    AsyncFilePickerDialogImpl, AsyncFileSaveDialogImpl, AsyncFolderPickerDialogImpl, AsyncMessageDialogImpl,
    DialogFutureType, FilePickerDialogImpl, FileSaveDialogImpl, FolderPickerDialogImpl, MessageDialogImpl,
};
use crate::message_dialog::{MessageDialog, MessageDialogResult};
use crate::{FileDialog, FileHandle};
use std::path::PathBuf;
use std::sync::OnceLock;

/// What a file dialog asks the Android host for.
#[derive(Debug, Clone)]
pub enum AndroidRequest {
    /// Open one document (`many`: one or more).
    Open { many: bool, extensions: Vec<String> },
    /// Save a document; `name` is the name the dialog suggests.
    Save { name: String, extensions: Vec<String> },
    /// Pick a folder.
    Folder,
}

/// The host's answer: local paths, or `None` when the person cancelled.
pub type AndroidAnswer = DialogFutureType<Option<Vec<PathBuf>>>;

type Handler = Box<dyn Fn(AndroidRequest) -> AndroidAnswer + Send + Sync>;

static HANDLER: OnceLock<Handler> = OnceLock::new();

/// Installs the handler that answers file dialogs (once; later calls are ignored).
pub fn set_android_handler(handler: impl Fn(AndroidRequest) -> AndroidAnswer + Send + Sync + 'static) {
    let _ = HANDLER.set(Box::new(handler));
}

fn ready<T: Send + 'static>(value: T) -> DialogFutureType<T> {
    Box::pin(std::future::ready(value))
}

fn extensions(dialog: &FileDialog) -> Vec<String> {
    dialog.filters.iter().flat_map(|f| f.extensions.iter().cloned()).collect()
}

fn ask(request: AndroidRequest) -> AndroidAnswer {
    match HANDLER.get() {
        Some(handler) => handler(request),
        None => ready(None),
    }
}

fn one(answer: AndroidAnswer) -> DialogFutureType<Option<FileHandle>> {
    Box::pin(async move { answer.await.and_then(|paths| paths.into_iter().next()).map(FileHandle::from) })
}

fn all(answer: AndroidAnswer) -> DialogFutureType<Option<Vec<FileHandle>>> {
    Box::pin(async move { answer.await.map(|paths| paths.into_iter().map(FileHandle::from).collect()) })
}

impl FilePickerDialogImpl for FileDialog {
    fn pick_file(self) -> Option<PathBuf> {
        None
    }
    fn pick_files(self) -> Option<Vec<PathBuf>> {
        None
    }
}

impl AsyncFilePickerDialogImpl for FileDialog {
    fn pick_file_async(self) -> DialogFutureType<Option<FileHandle>> {
        one(ask(AndroidRequest::Open { many: false, extensions: extensions(&self) }))
    }
    fn pick_files_async(self) -> DialogFutureType<Option<Vec<FileHandle>>> {
        all(ask(AndroidRequest::Open { many: true, extensions: extensions(&self) }))
    }
}

impl FolderPickerDialogImpl for FileDialog {
    fn pick_folder(self) -> Option<PathBuf> {
        None
    }
    fn pick_folders(self) -> Option<Vec<PathBuf>> {
        None
    }
}

impl AsyncFolderPickerDialogImpl for FileDialog {
    fn pick_folder_async(self) -> DialogFutureType<Option<FileHandle>> {
        one(ask(AndroidRequest::Folder))
    }
    fn pick_folders_async(self) -> DialogFutureType<Option<Vec<FileHandle>>> {
        all(ask(AndroidRequest::Folder))
    }
}

impl FileSaveDialogImpl for FileDialog {
    fn save_file(self) -> Option<PathBuf> {
        None
    }
}

impl AsyncFileSaveDialogImpl for FileDialog {
    fn save_file_async(self) -> DialogFutureType<Option<FileHandle>> {
        let name = self.file_name.clone().unwrap_or_else(|| "document.pdf".into());
        one(ask(AndroidRequest::Save { name, extensions: extensions(&self) }))
    }
}

impl MessageDialogImpl for MessageDialog {
    fn show(self) -> MessageDialogResult {
        MessageDialogResult::Cancel
    }
}

impl AsyncMessageDialogImpl for MessageDialog {
    fn show_async(self) -> DialogFutureType<MessageDialogResult> {
        ready(MessageDialogResult::Cancel)
    }
}
