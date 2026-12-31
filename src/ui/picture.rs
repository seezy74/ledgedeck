//! Reading pictures that others have made: covers and the icons of programs.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use gtk::gdk_pixbuf::PixbufLoader;
use gtk::prelude::*;
use gtk::{gdk, glib};
use tokio::sync::{Semaphore, oneshot};

use crate::fl;

const FILE_LIMIT: u64 = 20 * 1024 * 1024;
/// Pictures with more pixels would need too much memory to decode.
const PIXEL_LIMIT: u64 = 50_000_000;
/// For decoding an icon. An SVG can be small and still keep the decoder busy for
/// minutes, with filters for example. But the computer may also just have had too
/// much else to do.
const LIMITS: Limits = Limits {
    patience: Duration::from_secs(3),
    rest: Duration::from_secs(60 * 60),
};

/// How a picture becomes one of the wanted size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// A full square, without what sticks out.
    Crop,
    /// All of it, with its longer side as long as wanted.
    Whole,
}

/// A decoded picture on its way to the main thread.
pub struct Pixels {
    bytes: glib::Bytes,
    width: i32,
    height: i32,
    stride: usize,
    alpha: bool,
}

/// The start of a picture file, as far as the deck needs to know it.
struct Header {
    /// The loader's name for the format.
    format: &'static str,
    width: u32,
    height: u32,
}

/// Format and size of a PNG or JPEG. The decoder would allocate the whole
/// picture before it could be stopped, so this has to be known first. `None`
/// for other formats and wherever a decoder might read a different size.
fn header(data: &[u8]) -> Option<Header> {
    let (format, width, height) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        // The first chunk has to say the size.
        if data.get(8..16)? != b"\0\0\0\x0dIHDR" {
            return None;
        }
        let number = |at| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
        ("png", number(16)?, number(20)?)
    } else {
        let (width, height) = jpeg_size(data.strip_prefix(&[0xff, 0xd8])?)?;
        ("jpeg", width, height)
    };
    (width > 0 && height > 0).then_some(Header {
        format,
        width,
        height,
    })
}

/// The size in the only frame header before the first scan. Anything unexpected
/// on the way there is refused rather than skipped.
fn jpeg_size(mut data: &[u8]) -> Option<(u32, u32)> {
    let mut size = None;
    loop {
        data = data.strip_prefix(&[0xff])?;
        // Any number of fill bytes may precede a marker.
        while let Some(rest) = data.strip_prefix(&[0xff]) {
            data = rest;
        }
        let (&marker, rest) = data.split_first()?;
        // Markers without a length, and the one for hierarchical pictures.
        if matches!(marker, 0x00 | 0x01 | 0xd0..=0xd9 | 0xde) {
            return None;
        }
        if marker == 0xda {
            return size;
        }
        let length = usize::from(u16::from_be_bytes(rest.get(..2)?.try_into().ok()?));
        let content = rest.get(2..length)?;
        // The frame headers; the three exceptions define tables.
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let number = |at| {
                Some(u16::from_be_bytes(
                    content.get(at..at + 2)?.try_into().ok()?,
                ))
            };
            let frame = (u32::from(number(3)?), u32::from(number(1)?));
            if size.replace(frame).is_some() {
                return None;
            }
        }
        data = &rest[length..];
    }
}

/// A file as it was when it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Version {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

/// The content of a regular file within the limit.
fn read(path: &Path) -> Option<(Vec<u8>, Version)> {
    // Without waiting for a writer, should it be a pipe. Type and size are
    // asked of what has been opened, so nothing can be swapped in between.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > FILE_LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    // It may still grow.
    file.take(FILE_LIMIT).read_to_end(&mut bytes).ok()?;
    let version = Version {
        path: path.to_owned(),
        size: metadata.len(),
        modified: metadata.modified().ok(),
    };
    Some((bytes, version))
}

/// The decoder for a picture, `None` if it must not be decoded. An SVG has no
/// pixels of its own: it is drawn in the wanted size by a process of its own.
fn decoder(path: &Path, bytes: &[u8], fit: Fit) -> Option<PixbufLoader> {
    let is_svg = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
    let format = if is_svg && fit == Fit::Whole {
        "svg"
    } else {
        let header = header(bytes)?;
        if u64::from(header.width) * u64::from(header.height) > PIXEL_LIMIT {
            return None;
        }
        header.format
    };
    // Only the decoder for the format whose header has been checked.
    PixbufLoader::with_type(format).ok()
}

/// The size to decode a picture in.
fn scaled(width: i32, height: i32, size: i32, fit: Fit) -> (i32, i32) {
    let (shorter, longer) = (width.min(height), width.max(height));
    let whole = f64::from(size) / f64::from(longer);
    let scale = match fit {
        // The shorter side fills the square; a very long one stays limited.
        Fit::Crop => (f64::from(size) / f64::from(shorter)).min(whole * 4.0),
        Fit::Whole => whole,
    };
    let scaled = |side: i32| ((f64::from(side) * scale).round() as i32).max(1);
    (scaled(width), scaled(height))
}

/// Reads a picture and brings it to `size` pixels: a PNG or JPEG, or an SVG if
/// all of it is wanted. `None` if it is no readable picture of a reasonable size.
pub fn load(path: &Path, size: i32, fit: Fit) -> Option<Pixels> {
    let (bytes, _) = read(path)?;
    decode(path, &bytes, size, fit)
}

fn decode(path: &Path, bytes: &[u8], size: i32, fit: Fit) -> Option<Pixels> {
    let loader = decoder(path, bytes, fit)?;
    loader.connect_size_prepared(move |loader, width, height| {
        let (width, height) = scaled(width, height, size, fit);
        loader.set_size(width, height);
    });
    let written = loader.write(bytes);
    let closed = loader.close();
    written.ok()?;
    closed.ok()?;

    let picture = loader.pixbuf()?;
    let (width, height) = (picture.width().min(size), picture.height().min(size));
    let (left, top) = (
        (picture.width() - width) / 2,
        (picture.height() - height) / 2,
    );
    let part = picture.new_subpixbuf(left, top, width, height).copy()?;
    Some(Pixels {
        bytes: part.read_pixel_bytes(),
        width,
        height,
        stride: usize::try_from(part.rowstride()).ok()?,
        alpha: part.has_alpha(),
    })
}

/// Reads the icon of a key, all of it. It may be a file that somebody has put
/// there, on a disk that is asleep, so nothing else waits for it: neither the main
/// thread nor the few that GIO has for covers and for saving. That can take as long
/// as the disk wants. `None` if it is no picture or takes too long to decode, and
/// then for a while, or until the file changes.
pub async fn load_icon(path: PathBuf, size: i32) -> Option<Pixels> {
    let decode = move |path: &Path, bytes: &[u8]| decode(path, bytes, size, Fit::Whole);
    load_within(path, LIMITS, decode).await
}

#[derive(Debug, Clone, Copy)]
struct Limits {
    /// How long decoding may take.
    patience: Duration,
    /// How long a file that took longer is left alone.
    rest: Duration,
}

/// So many icons are decoded at a time: enough that a few slow ones do not keep the
/// others waiting.
static DECODERS: Semaphore = Semaphore::const_new(8);
static TOO_SLOW: Mutex<Vec<Slow>> = Mutex::new(Vec::new());

/// A file that has taken too long to decode.
struct Slow {
    file: Version,
    since: Instant,
    /// Gone as soon as the decoder has ended, which nobody can make it do.
    decoder: Weak<()>,
}

type Content = Arc<(Vec<u8>, Version)>;

/// The files that are being read, each with those who wait for it.
static READING: Mutex<BTreeMap<PathBuf, Vec<oneshot::Sender<Option<Content>>>>> =
    Mutex::new(BTreeMap::new());

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn load_within<T: Send + 'static>(
    path: PathBuf,
    limits: Limits,
    decode: impl FnOnce(&Path, &[u8]) -> Option<T> + Send + 'static,
) -> Option<T> {
    let content = read_once(path, read).await?;
    let file = content.1.clone();
    let _permit = DECODERS.acquire().await.ok()?;
    if is_too_slow(&file, limits.rest) {
        return None;
    }
    let alive = Arc::new(());
    let decoder = Arc::downgrade(&alive);
    let decoding = in_thread(move || {
        let _alive = alive;
        let (bytes, file) = &*content;
        decode(&file.path, bytes)
    });
    if let Ok(result) = glib::future_with_timeout(limits.patience, decoding).await {
        return result.flatten();
    }
    // The decoder cannot be stopped. It goes on alone, but only this once.
    let path = file.path.display().to_string();
    tracing::warn!("{}", fl!("symbol-too-slow", path = path));
    let mut slow = lock(&TOO_SLOW);
    slow.retain(|slow| slow.file.path != file.path);
    slow.push(Slow {
        file,
        since: Instant::now(),
        decoder,
    });
    None
}

/// Whether this file has to be left alone for now. If it has rested long enough,
/// it is forgotten.
fn is_too_slow(file: &Version, rest: Duration) -> bool {
    let mut slow = lock(&TOO_SLOW);
    let Some(index) = slow.iter().position(|slow| slow.file == *file) else {
        return false;
    };
    let is_resting = slow[index].since.elapsed() < rest || slow[index].decoder.strong_count() > 0;
    if !is_resting {
        slow.remove(index);
    }
    is_resting
}

/// Reads a file, or waits for somebody else who is reading it already. A read
/// cannot be stopped, so on a drive that hangs there would be one more with every
/// attempt.
async fn read_once(
    path: PathBuf,
    read: impl FnOnce(&Path) -> Option<(Vec<u8>, Version)> + Send + 'static,
) -> Option<Content> {
    let (waiter, content) = oneshot::channel();
    let is_first = {
        let mut reading = lock(&READING);
        let is_first = !reading.contains_key(&path);
        let waiting = reading.entry(path.clone()).or_default();
        waiting.retain(|waiter| !waiter.is_closed());
        waiting.push(waiter);
        is_first
    };
    if is_first {
        let file = path.clone();
        let run = move || {
            let content = read(&file).map(Arc::new);
            let waiting = lock(&READING).remove(&file).unwrap_or_default();
            for waiter in waiting {
                // It may just have stopped waiting.
                let _ = waiter.send(content.clone());
            }
        };
        if thread::Builder::new()
            .name("icon".into())
            .spawn(run)
            .is_err()
        {
            lock(&READING).remove(&path);
        }
    }
    content.await.ok()?
}

/// Runs this on a thread of its own, `None` if that fails.
async fn in_thread<T: Send + 'static>(task: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (done, result) = oneshot::channel();
    let run = move || {
        // Nobody may be waiting any more.
        let _ = done.send(task());
    };
    thread::Builder::new().name("icon".into()).spawn(run).ok()?;
    result.await.ok()
}

impl Pixels {
    pub fn texture(&self) -> gdk::MemoryTexture {
        let format = if self.alpha {
            gdk::MemoryFormat::R8g8b8a8
        } else {
            gdk::MemoryFormat::R8g8b8
        };
        gdk::MemoryTexture::new(self.width, self.height, format, &self.bytes, self.stride)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use gtk::gdk_pixbuf::{Colorspace, Pixbuf};

    use super::*;

    fn png(path: &Path, width: i32, height: i32) {
        let picture = Pixbuf::new(Colorspace::Rgb, false, 8, width, height).unwrap();
        picture.fill(0x33_66_99_ff);
        picture.savev(path, "png", &[]).unwrap();
    }

    #[test]
    fn a_cover_is_scaled_and_cropped_to_a_square() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.png");
        png(&path, 600, 300);
        let pixels = load(&path, 176, Fit::Crop).unwrap();
        assert_eq!((pixels.width, pixels.height), (176, 176));
    }

    /// The icon of a program must not lose its edges.
    #[test]
    fn a_whole_picture_keeps_its_proportions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("i.png");
        let size = |path: &Path| load(path, 128, Fit::Whole).map(|p| (p.width, p.height));
        png(&path, 320, 160);
        assert_eq!(size(&path), Some((128, 64)));
        png(&path, 16, 32);
        assert_eq!(size(&path), Some((64, 128)));

        let path = dir.path().join("i.SVG");
        let svg = |size: &str| {
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\" {size}><rect width=\"9\"/></svg>")
        };
        fs::write(&path, svg("viewBox=\"0 0 48 24\"")).unwrap();
        assert_eq!(size(&path), Some((128, 64)));
        // It only says so; nothing of that size is ever drawn.
        fs::write(&path, svg("width=\"1000000\" height=\"1000000\"")).unwrap();
        assert_eq!(size(&path), Some((128, 128)));
        assert!(load(&path, 128, Fit::Crop).is_none(), "no cover");
        fs::write(&path, "<svg").unwrap();
        assert_eq!(size(&path), None);
        fs::write(&path, vec![b' '; FILE_LIMIT as usize + 1]).unwrap();
        assert_eq!(size(&path), None);
    }

    #[test]
    fn unreadable_and_oversized_covers_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.png");
        assert!(load(&path, 88, Fit::Crop).is_none(), "missing");
        fs::write(&path, "no picture").unwrap();
        assert!(load(&path, 88, Fit::Crop).is_none(), "broken");
        assert!(load(dir.path(), 88, Fit::Crop).is_none(), "directory");
        // A valid picture followed by zeros up to just over the limit.
        png(&path, 8, 8);
        let file = File::options().write(true).open(&path).unwrap();
        file.set_len(FILE_LIMIT + 1).unwrap();
        assert!(load(&path, 88, Fit::Crop).is_none(), "too large");
    }

    /// Just over the pixel limit, yet small as a file.
    const HUGE: i32 = 7100;

    fn save(path: &Path, format: &str, width: i32, height: i32) {
        let picture = Pixbuf::new(Colorspace::Rgb, false, 8, width, height).unwrap();
        picture.fill(0x33_66_99_ff);
        picture.savev(path, format, &[]).unwrap();
    }

    #[test]
    fn a_picture_with_too_many_pixels_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        for format in ["png", "jpeg"] {
            let path = dir.path().join(format);
            save(&path, format, HUGE, HUGE);
            assert!(fs::metadata(&path).unwrap().len() < FILE_LIMIT);
            assert!(load(&path, 88, Fit::Crop).is_none(), "{format}");
        }
    }

    #[test]
    fn only_formats_with_a_checked_header_are_decoded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.bmp");
        save(&path, "bmp", 8, 8);
        assert!(load(&path, 88, Fit::Crop).is_none());
        save(&path, "jpeg", 300, 200);
        assert_eq!(
            load(&path, 88, Fit::Crop).map(|p| (p.width, p.height)),
            Some((88, 88))
        );
    }

    /// A segment of a JPEG: marker, length and content.
    fn segment(marker: u8, content: &[u8]) -> Vec<u8> {
        let length = u16::try_from(content.len() + 2).unwrap();
        [&[0xff, marker][..], &length.to_be_bytes(), content].concat()
    }

    fn frame(marker: u8, width: u16, height: u16) -> Vec<u8> {
        let (w, h) = (width.to_be_bytes(), height.to_be_bytes());
        segment(marker, &[8, h[0], h[1], w[0], w[1], 1, 1, 0x11, 0])
    }

    fn jpeg(segments: &[Vec<u8>]) -> Vec<u8> {
        let scan = segment(0xda, &[1, 1, 0, 0, 63, 0]);
        [vec![0xff, 0xd8], segments.concat(), scan].concat()
    }

    #[test]
    fn the_header_cannot_name_two_sizes() {
        let size = |data: &[u8]| header(data).map(|h| (h.width, h.height));
        let big = frame(0xc0, 640, 480);
        assert_eq!(size(&jpeg(std::slice::from_ref(&big))), Some((640, 480)));
        // A thumbnail inside another segment is not the picture.
        let thumbnail = segment(0xe1, &jpeg(&[frame(0xc0, 8, 8)]));
        assert_eq!(size(&jpeg(&[thumbnail, big.clone()])), Some((640, 480)));
        assert_eq!(size(&jpeg(&[frame(0xc0, 8, 8), big.clone()])), None);
        assert_eq!(size(&jpeg(&[frame(0xc2, 8, 8), big.clone()])), None);
        // A decoder might resynchronise where this reader did not.
        assert_eq!(size(&jpeg(&[vec![0], big.clone()])), None);
        assert_eq!(size(&jpeg(&[frame(0xc0, 640, 0)])), None);
        assert_eq!(size(&jpeg(&[])), None);
        assert_eq!(size(&big), None);

        let png = |first: &[u8]| {
            let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\x0d".to_vec();
            data.extend_from_slice(first);
            data.extend_from_slice(&[0, 0, 2, 128, 0, 0, 1, 224, 8, 2, 0, 0, 0]);
            data
        };
        assert_eq!(size(&png(b"IHDR")), Some((640, 480)));
        assert_eq!(size(&png(b"CgBI")), None);
        assert_eq!(size(&png(b"IHDR")[..20]), None);
    }

    #[test]
    fn a_pipe_does_not_block_the_reader() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        let (done, result) = std::sync::mpsc::channel();
        // Without a writer, a plain open would wait for ever.
        std::thread::spawn(move || done.send(read(&path).is_none()));
        assert_eq!(result.recv_timeout(Duration::from_secs(5)), Ok(true));
    }

    fn wait<T>(future: impl Future<Output = T>) -> T {
        let context = glib::MainContext::new();
        let wait = || context.block_on(future);
        context.with_thread_default(wait).unwrap()
    }

    const SHORT: Duration = Duration::from_millis(100);
    const LONG: Duration = Duration::from_millis(1500);
    /// Longer than any test.
    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn an_icon_that_takes_too_long_is_not_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("i.svg");
        fs::write(&path, "slow").unwrap();
        let tries = Arc::new(AtomicUsize::new(0));
        let load = |patience, time| {
            let tries = tries.clone();
            let limits = Limits {
                patience,
                rest: HOUR,
            };
            wait(load_within(path.clone(), limits, move |_, bytes| {
                tries.fetch_add(1, Ordering::Relaxed);
                thread::sleep(time);
                Some(bytes.len())
            }))
        };
        let start = Instant::now();
        assert_eq!(load(SHORT, LONG), None);
        assert_eq!(load(SHORT, Duration::ZERO), None, "the same file");
        assert!(start.elapsed() < LONG, "waited for it");
        assert_eq!(tries.load(Ordering::Relaxed), 1);
        // Somebody has made it simpler.
        fs::write(&path, "quick").unwrap();
        assert_eq!(load(LONG, Duration::ZERO), Some(5));
        assert_eq!(load(LONG, Duration::ZERO), Some(5));
        // An error is no reason to remember it.
        let limits = Limits {
            patience: LONG,
            rest: HOUR,
        };
        let broken = |path: &Path| wait(load_within(path.into(), limits, |_, _| None::<()>));
        assert_eq!(broken(&path), None);
        assert_eq!(load(LONG, Duration::ZERO), Some(5));
    }

    /// The computer may just have been busy, and the deck runs for weeks.
    #[test]
    fn a_slow_icon_gets_another_chance_after_a_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("i.svg");
        fs::write(&path, "slow").unwrap();
        let load = |rest, release: Option<std::sync::mpsc::Receiver<()>>| {
            let limits = Limits {
                patience: SHORT,
                rest,
            };
            wait(load_within(path.clone(), limits, move |_, _| {
                release
                    .is_none_or(|release| release.recv().is_ok())
                    .then_some(())
            }))
        };
        let (release, hanging) = std::sync::mpsc::channel();
        assert_eq!(load(HOUR, Some(hanging)), None);
        // The first attempt is still going on; a second one would only add to it.
        assert_eq!(load(Duration::ZERO, None), None);
        release.send(()).unwrap();
        let is_decoding = || {
            let slow = lock(&TOO_SLOW);
            let slow = slow.iter().find(|slow| slow.file.path == path).unwrap();
            slow.decoder.strong_count() > 0
        };
        while is_decoding() {
            thread::sleep(SHORT / 10);
        }
        assert_eq!(load(HOUR, None), None);
        assert_eq!(load(Duration::ZERO, None), Some(()));
        // All is forgiven.
        assert_eq!(load(HOUR, None), Some(()));
    }

    /// Such as on a network drive whose server is gone.
    #[test]
    fn a_file_that_hangs_is_read_only_once_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("i.png");
        let reads = Arc::new(AtomicUsize::new(0));
        let (release, hanging) = std::sync::mpsc::channel::<()>();
        let hanging = Arc::new(Mutex::new(hanging));
        let read = || {
            let (reads, hanging) = (reads.clone(), hanging.clone());
            read_once(path.clone(), move |path| {
                reads.fetch_add(1, Ordering::Relaxed);
                hanging.lock().unwrap().recv().unwrap();
                read(path)
            })
        };
        fs::write(&path, "content").unwrap();
        // The keys are built again and again, and nobody waits for the old ones.
        for _ in 0..50 {
            let outcome = wait(glib::future_with_timeout(SHORT / 50, read()));
            assert!(outcome.is_err());
        }
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        let waiting = |path: &Path| READING.lock().unwrap().get(path).map(Vec::len);
        assert!(waiting(&path) <= Some(1), "{:?}", waiting(&path));

        // Several keys with the same icon get it from the same attempt.
        let later = async {
            glib::timeout_future(SHORT).await;
            release.send(()).unwrap();
        };
        let both = futures_util::future::join(read(), read());
        let ((first, second), ()) = wait(futures_util::future::join(both, later));
        for content in [first, second] {
            assert_eq!(content.unwrap().0, b"content");
        }
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        // Afterwards it is read again, as it may have changed.
        assert_eq!(waiting(&path), None);
        release.send(()).unwrap();
        assert!(wait(read()).is_some());
        assert_eq!(reads.load(Ordering::Relaxed), 2);
    }

    /// Covers and the settings are read and written in the threads of GIO.
    #[test]
    fn slow_icons_hold_up_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let slow = (0..40).map(|number| {
            let path = dir.path().join(number.to_string());
            fs::write(&path, "slow").unwrap();
            let limits = Limits {
                patience: SHORT,
                rest: HOUR,
            };
            load_within(path, limits, |_, _| {
                thread::sleep(LONG);
                Some(())
            })
        });
        let slow = futures_util::future::join_all(slow);
        let other = async {
            // After the icons have begun.
            glib::timeout_future(SHORT / 2).await;
            let start = Instant::now();
            gtk::gio::spawn_blocking(|| ()).await.unwrap();
            start.elapsed()
        };
        let (icons, waited) = wait(futures_util::future::join(slow, other));
        assert!(waited < LONG / 4, "{waited:?}");
        assert!(icons.iter().all(Option::is_none));
    }
}
