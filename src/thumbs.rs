//! Миниатюры файлов — те же картинки, что показывает Проводник: STL, 3MF, модели КОМПАСа, PDF, фото.
//! Картинку делает Windows (программы сами ставят свои обработчики), мы только спрашиваем её в фоне.

use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::SystemTime;

/// Сторона миниатюры в пикселях
const SIDE: i32 = 96;
/// Сколько картинок держать в памяти видеокарты
const KEEP: usize = 300;

type Key = (PathBuf, Option<SystemTime>);

pub struct Thumbs {
    tx: Sender<Key>,
    rx: Receiver<(Key, Option<egui::ColorImage>)>,
    /// None — ещё нет или у файла нет миниатюры
    map: HashMap<Key, (Option<egui::TextureHandle>, u64)>,
    tick: u64,
}

/// У этих типов картинка помогает узнать файл; у остальных хватает значка
fn wanted(p: &Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "stl" | "3mf" | "obj" | "step" | "stp" | "m3d" | "a3d" | "cdw" | "frw" | "sldprt" | "sldasm" | "slddrw" | "ipt" | "iam" | "f3d" | "skp" | "3dm"
            | "blend" | "dwg" | "pdf" | "png" | "jpg" | "jpeg" | "bmp" | "webp" | "heic" | "gif" | "tif" | "tiff" | "cdr" | "psd" | "ai" | "svg" | "gcode"
            | "bgcode" | "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" | "cr2" | "cr3" | "nef" | "arw" | "dng"
    )
}

impl Thumbs {
    pub fn start(ctx: &egui::Context) -> Self {
        let (tx, want) = channel::<Key>();
        let (done, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _com = shell::Com::new();
            let mut stack: Vec<Key> = Vec::new();
            loop {
                if stack.is_empty() {
                    match want.recv() {
                        Ok(k) => stack.push(k),
                        Err(_) => return,
                    }
                }
                stack.extend(want.try_iter());
                // сначала то, что попросили последним: это на экране прямо сейчас
                let Some(k) = stack.pop() else { continue };
                // картинку рисует чужая программа внутри нашей (КОМПАС, Adobe…): упадёт на файле дважды — обойдёмся значком
                let now = if crate::safe::is_online_only(&k.0) { None } else { crate::reopen::reading(&k.0) };
                let img = now.and_then(|_now| shell::thumbnail(&k.0, SIDE));
                if done.send((k, img)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self { tx, rx, map: HashMap::new(), tick: 0 }
    }

    /// Забрать готовые картинки (раз за кадр)
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.tick += 1;
        for (k, img) in self.rx.try_iter() {
            if let Some(slot) = self.map.get_mut(&k) {
                slot.0 = img.map(|i| ctx.load_texture("thumb", i, egui::TextureOptions::LINEAR));
            }
        }
        if self.map.len() > KEEP {
            // давно не показанные — вон
            let mut ages: Vec<u64> = self.map.values().map(|v| v.1).collect();
            ages.sort_unstable();
            let limit = ages[ages.len() - KEEP * 2 / 3];
            self.map.retain(|_, v| v.1 >= limit);
        }
    }

    /// Миниатюра, если уже готова; первый вызов ставит её в очередь
    pub fn get(&mut self, path: &Path, at: Option<SystemTime>) -> Option<egui::TextureHandle> {
        if !wanted(path) {
            return None;
        }
        let tick = self.tick;
        let key = (path.to_path_buf(), at);
        if let Some(v) = self.map.get_mut(&key) {
            v.1 = tick;
            return v.0.clone();
        }
        let _ = self.tx.send(key.clone());
        self.map.insert(key, (None, tick));
        None
    }
}

/// Деталь КОМПАСа нарисована на белом листе — на тёмной панели он режет глаза. Белое делаем прозрачным,
/// пустые поля обрезаем. Альфа на выходе уже умножена.
fn cut_white(img: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = |i: usize| img.get_pixel((i % w) as u32, (i / w) as u32).0;
    let low = |i: usize| px(i)[..3].iter().copied().min().unwrap_or(0);
    let near = |i: usize| {
        let (x, y) = (i % w, i / w);
        [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten()
    };
    // чистый белый и почти белая рябь рядом с ним: картинка в файле сжата с потерями, квадратами по 8 точек
    let mut paper = vec![u8::MAX; w * h];
    let mut queue: std::collections::VecDeque<usize> = (0..w * h).filter(|i| low(*i) >= 254).collect();
    queue.iter().for_each(|i| paper[*i] = 0);
    while let Some(i) = queue.pop_front() {
        for j in near(i) {
            if paper[i] < 8 && paper[j] == u8::MAX && low(j) >= 232 {
                paper[j] = paper[i] + 1;
                queue.push_back(j);
            }
        }
    }
    let mut out = image::RgbaImage::new(w as u32, h as u32);
    let mut rows = vec![0; h];
    for i in (0..w * h).filter(|i| paper[*i] == u8::MAX) {
        let [r, g, b, _] = px(i);
        // край детали сглажен с белым: вычитаем белое, иначе вокруг останется светлая кайма
        let m = if near(i).any(|j| paper[j] != u8::MAX) { low(i) } else { 0 };
        out.put_pixel((i % w) as u32, (i / w) as u32, image::Rgba([r - m, g - m, b - m, 255 - m]));
        rows[i / w] += 1;
    }
    let ys = span(&rows);
    let mut cols = vec![0; w];
    (0..w * h).filter(|i| paper[*i] == u8::MAX && ys.contains(&(i / w))).for_each(|i| cols[i % w] += 1);
    let xs = span(&cols);
    if xs.is_empty() || ys.is_empty() {
        return out;
    }
    image::imageops::crop_imm(&out, xs.start as u32, ys.start as u32, xs.len() as u32, ys.len() as u32).to_image()
}

/// Где на листе сама деталь (точек в каждой строке или столбце). Мелочь далеко в стороне — начало координат,
/// обрывок эскиза — не в счёт: из-за неё деталь вышла бы вдвое меньше и прижатой к краю
fn span(ink: &[usize]) -> std::ops::Range<usize> {
    let mut parts: Vec<(std::ops::Range<usize>, usize)> = Vec::new();
    for (i, n) in ink.iter().enumerate().filter(|(_, n)| **n > 0) {
        match parts.last_mut() {
            Some((r, sum)) if i - r.end < ink.len() / 12 => (r.end, *sum) = (i + 1, *sum + n),
            _ => parts.push((i..i + 1, *n)),
        }
    }
    let all: usize = ink.iter().sum();
    parts.retain(|(_, sum)| sum * 30 >= all);
    match (parts.first(), parts.last()) {
        (Some(a), Some(b)) => a.0.start..b.0.end,
        _ => 0..0,
    }
}

#[cfg(windows)]
mod shell {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};

    pub struct Com(bool);
    impl Com {
        pub fn new() -> Self {
            // SAFETY: включаем COM в своём фоновом потоке, выключаем в Drop там же
            Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: парный вызов
                unsafe { CoUninitialize() }
            }
        }
    }

    pub fn thumbnail(p: &Path, side: i32) -> Option<egui::ColorImage> {
        // SAFETY: обычные вызовы оболочки; картинку GDI освобождаем сразу после чтения пикселей
        unsafe {
            let model = crate::kompas::is_model(p);
            let ask = if model { side * 2 } else { side }; // запас: поля вокруг детали обрежем
            let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None).ok()?;
            let bmp = f.GetImage(SIZE { cx: ask, cy: ask }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).ok()?;
            let img = pixels(bmp);
            let _ = DeleteObject(bmp.into());
            let img = if model { cut_white(&img?) } else { img? };
            Some(shrink(img, side as u32))
        }
    }

    unsafe fn pixels(bmp: HBITMAP) -> Option<image::RgbaImage> {
        let mut info = BITMAP::default();
        if GetObjectW(bmp.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 2048 || h > 2048 {
            return None;
        }
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // строки сверху вниз
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return None;
        }
        // нет ни одного непрозрачного пикселя — значит, прозрачности в картинке просто нет
        let opaque = px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2); // BGR → RGB
            if opaque {
                p[3] = 255;
            }
        }
        image::RgbaImage::from_raw(w as u32, h as u32, px)
    }

    /// Уменьшить до нужного размера с сохранением пропорций (альфа уже умножена — смешивать можно прямо так)
    fn shrink(img: image::RgbaImage, side: u32) -> egui::ColorImage {
        let (w, h) = img.dimensions();
        let k = side as f32 / w.max(h) as f32;
        let img = if k < 0.99 {
            image::imageops::resize(&img, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), image::imageops::FilterType::Triangle)
        } else {
            img
        };
        egui::ColorImage::from_rgba_premultiplied([img.width() as usize, img.height() as usize], img.as_raw())
    }
}

#[cfg(not(windows))]
mod shell {
    use super::*;
    pub struct Com;
    impl Com {
        pub fn new() -> Self {
            Com
        }
    }
    pub fn thumbnail(_p: &Path, _side: i32) -> Option<egui::ColorImage> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn white_paper_is_cut_from_kompas_pictures() {
        let mut img = image::RgbaImage::from_pixel(20, 20, Rgba([255; 4]));
        for y in 5..15 {
            for x in 8..12 {
                img.put_pixel(x, y, Rgba([90, 90, 90, 255]));
            }
        }
        img.put_pixel(7, 9, Rgba([240, 238, 236, 255])); // рябь от сжатия — тоже бумага
        let out = cut_white(&img);
        assert_eq!(out.dimensions(), (4, 10), "поля обрезаны");
        assert_eq!(out.get_pixel(1, 5).0, [90, 90, 90, 255], "внутри деталь не тронута");
        assert_eq!(out.get_pixel(0, 5).0, [0, 0, 0, 165], "край без белой каймы");
        assert_eq!(cut_white(&image::RgbaImage::from_pixel(4, 4, Rgba([255; 4]))).get_pixel(0, 0).0, [0; 4], "пустой лист не ломает");
    }

    #[test]
    fn stray_mark_does_not_shift_the_part() {
        // так лежит крышка пульта на миниатюре КОМПАСа: деталь вверху, под ней — обрывок эскиза
        let mut img = image::RgbaImage::from_pixel(192, 192, Rgba([255; 4]));
        let mut fill = |xs: std::ops::Range<u32>, ys: std::ops::Range<u32>| ys.for_each(|y| xs.clone().for_each(|x| img.put_pixel(x, y, Rgba([60, 120, 120, 255]))));
        fill(64..126, 0..93);
        fill(90..98, 177..182);
        assert_eq!(cut_white(&img).dimensions(), (62, 93));
        // а вторая деталь сборки — не мелочь
        let mut img = image::RgbaImage::from_pixel(192, 192, Rgba([255; 4]));
        let mut fill = |xs: std::ops::Range<u32>, ys: std::ops::Range<u32>| ys.for_each(|y| xs.clone().for_each(|x| img.put_pixel(x, y, Rgba([60, 120, 120, 255]))));
        fill(20..120, 10..60);
        fill(20..60, 150..170);
        assert_eq!(cut_white(&img).dimensions(), (100, 160));
    }
}
