//! Custom PdfCraft Android patch: an in-process clipboard for Android, where arboard has no
//! backend. Text copied in the app can be pasted in the app. The host app can move text to and
//! from the system clipboard with [`crate::android_set_text`] and [`crate::android_take_text`].

use std::{borrow::Cow, path::PathBuf, sync::Mutex};

#[cfg(feature = "image-data")]
use crate::ImageData;
use crate::Error;

static TEXT: Mutex<Option<String>> = Mutex::new(None);
static OUTGOING: Mutex<Option<String>> = Mutex::new(None);

/// Puts `text` on the in-process clipboard (the system clipboard changed).
pub fn android_set_text(text: String) {
	*TEXT.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
}

/// The text the app copied since the last call, for the system clipboard.
pub fn android_take_text() -> Option<String> {
	OUTGOING.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn store(text: Option<String>) {
	*TEXT.lock().unwrap_or_else(|e| e.into_inner()) = text.clone();
	*OUTGOING.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.unwrap_or_default());
}

pub(crate) struct Clipboard;

impl Clipboard {
	pub(crate) fn new() -> Result<Self, Error> {
		Ok(Clipboard)
	}
}

pub(crate) struct Get<'clipboard>(std::marker::PhantomData<&'clipboard mut Clipboard>);

impl<'clipboard> Get<'clipboard> {
	pub(crate) fn new(_: &'clipboard mut Clipboard) -> Self {
		Get(std::marker::PhantomData)
	}
	pub(crate) fn text(self) -> Result<String, Error> {
		TEXT.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or(Error::ContentNotAvailable)
	}
	#[cfg(feature = "image-data")]
	pub(crate) fn image(self) -> Result<ImageData<'static>, Error> {
		Err(Error::ContentNotAvailable)
	}
	pub(crate) fn html(self) -> Result<String, Error> {
		Err(Error::ContentNotAvailable)
	}
	pub(crate) fn file_list(self) -> Result<Vec<PathBuf>, Error> {
		Err(Error::ContentNotAvailable)
	}
}

pub(crate) struct Set<'clipboard>(std::marker::PhantomData<&'clipboard mut Clipboard>);

impl<'clipboard> Set<'clipboard> {
	pub(crate) fn new(_: &'clipboard mut Clipboard) -> Self {
		Set(std::marker::PhantomData)
	}
	pub(crate) fn text(self, text: Cow<'_, str>) -> Result<(), Error> {
		store(Some(text.into_owned()));
		Ok(())
	}
	pub(crate) fn html(self, _html: Cow<'_, str>, alt_text: Option<Cow<'_, str>>) -> Result<(), Error> {
		match alt_text {
			Some(alt) => {
				store(Some(alt.into_owned()));
				Ok(())
			}
			None => Err(Error::ClipboardNotSupported),
		}
	}
	#[cfg(feature = "image-data")]
	pub(crate) fn image(self, _image: ImageData) -> Result<(), Error> {
		Err(Error::ClipboardNotSupported)
	}
	pub(crate) fn file_list(self, _file_list: &[impl AsRef<std::path::Path>]) -> Result<(), Error> {
		Err(Error::ClipboardNotSupported)
	}
}

pub(crate) struct Clear<'clipboard>(std::marker::PhantomData<&'clipboard mut Clipboard>);

impl<'clipboard> Clear<'clipboard> {
	pub(crate) fn new(_: &'clipboard mut Clipboard) -> Self {
		Clear(std::marker::PhantomData)
	}
	pub(crate) fn clear(self) -> Result<(), Error> {
		store(None);
		Ok(())
	}
}
