//! Цветовые темы: фон и свет, поверхности, кнопки, метки, характер движения.

use super::motion::{Curve, IN_OUT, OUT, SETTLE, SLIDE};
use eframe::egui::Color32;

/// Заливка: градиент `a` → `b`, кромка и цвет текста на ней
#[derive(Clone, Copy)]
pub struct Fill {
    pub a: Color32,
    pub b: Color32,
    pub edge: Color32,
    pub text: Color32,
}

/// Логотип: плитка, её кромка, сам знак и его верхняя дуга
#[derive(Clone, Copy)]
pub struct Logo {
    pub bg: [Color32; 2],
    pub edge: Color32,
    pub main: Color32,
    pub accent: Color32,
}

/// Свет на фоне. Место и размер — в долях ширины и высоты панели
#[derive(Clone, Copy)]
pub struct Light {
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// обе стороны пятна мерить шириной: в высокой панели круг остаётся кругом
    pub by_width: bool,
    /// наклон, градусы
    pub turn: f32,
    pub color: Color32,
    /// непрозрачность в самом ярком месте
    pub power: f32,
    /// лента шёлка: насколько светлее края, изгиб, где он начинается, насколько перекручена. Нет — мягкое пятно
    pub silk: Option<[f32; 4]>,
    /// дрейф: секунд в одну сторону, куда (точки), во сколько раз вырастет, на сколько градусов повернётся
    pub secs: f32,
    pub go: [f32; 2],
    pub grow: f32,
    pub twist: f32,
    /// яркость в начале и в конце пути
    pub dim: [f32; 2],
}

/// Главная кнопка: единственный яркий акцент
#[derive(Clone, Copy)]
pub struct Main {
    pub stops: [Color32; 3],
    /// где средний цвет, 0..1
    pub mid: f32,
    pub text: Color32,
    /// блик по верхней кромке
    pub gloss: Color32,
    /// ореол: цвет, сдвиг вниз, размытие — и он же под курсором
    pub glow: (Color32, i8, u8),
    pub glow_hi: (Color32, i8, u8),
    pub radius: f32,
    /// нажатая кнопка сжимается до этого размера
    pub press: f32,
    /// под курсором градиент сдвигается к тёплому концу
    pub warm: bool,
}

/// Блик, который изредка пробегает по главной кнопке
#[derive(Clone, Copy)]
pub struct Sheen {
    pub every: f32,
    pub secs: f32,
    pub curve: Curve,
    pub alpha: f32,
}

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    /// подсказка в настройках
    pub about: &'static str,
    pub light: bool,

    /// фон: три цвета вдоль направления (градусы, как в CSS)
    pub base: [Color32; 3],
    pub mid: f32,
    pub deg: f32,
    pub lights: [Light; 4],
    /// на сколько свет отстаёт от прокрутки списка
    pub parallax: f32,

    pub text: Color32,
    pub text_2: Color32,
    /// заголовки разделов
    pub section: Color32,
    /// ссылки, совпадения поиска, рамка выбранного
    pub accent: Color32,

    /// меню и окна
    pub pane: Color32,
    /// карточка сверху вниз — и она же под курсором
    pub card: [Color32; 2],
    pub card_hi: [Color32; 2],
    pub edge: Color32,
    pub edge_hi: Color32,
    pub gloss: Color32,

    pub btn: Fill,
    pub btn_hi: Fill,
    /// дорожка переключателя: заливка и кромка
    pub track: [Color32; 2],
    /// выбранная вкладка и выбранный фильтр
    pub tab: Fill,
    /// ореол, который едет вместе с подложкой вкладки
    pub tab_glow: Color32,
    pub chip: Fill,
    pub logo: Logo,
    /// язычок у края экрана
    pub flap: Fill,
    pub main: Main,
    pub star: Color32,
    /// на сколько осветлить текст меток: у некоторых тем карточки светлее
    pub tint: f32,

    // ---- движение
    /// карточка под курсором: на сколько точек поднимается и за сколько секунд
    pub lift: f32,
    pub lift_secs: f32,
    pub btn_secs: f32,
    pub main_secs: f32,
    pub sheen: Option<Sheen>,
    /// переезд выбранной вкладки
    pub slide: (f32, Curve),
    /// раскрытие файлов
    pub open: (f32, Curve),
    pub pop_secs: f32,
    /// свет под курсором внутри карточки
    pub halo: Color32,
    /// список после смены фильтра: сдвиг, секунды, задержка между карточками
    pub refill: (f32, f32, f32),
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied_const(r, g, b, (a * 255.0 + 0.5) as u8)
}

const fn hexa(c: u32, a: f32) -> Color32 {
    rgba((c >> 16) as u8, (c >> 8) as u8, c as u8, a)
}

const fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    const fn m(x: u8, y: u8, t: f32) -> u8 {
        (x as f32 + (y as f32 - x as f32) * t + 0.5) as u8
    }
    Color32::from_rgb(m(a.r(), b.r(), t), m(a.g(), b.g(), t), m(a.b(), b.b(), t))
}

const fn veil(c: Color32, a: f32) -> Color32 {
    rgba(c.r(), c.g(), c.b(), a)
}

const WHITE: Color32 = Color32::WHITE;
const NONE: Color32 = Color32::TRANSPARENT;

/// Мягкое пятно, как размытый radial-gradient
const fn glow(at: [f32; 2], size: [f32; 2], turn: f32, color: Color32, power: f32, drift: Light) -> Light {
    Light { at, size, by_width: false, turn, color, power, silk: None, ..drift }
}

/// Широкая лента шёлка. Размеры — в долях ширины, чтобы изгиб не растягивался
const fn silk(at: [f32; 2], size: [f32; 2], turn: f32, color: Color32, power: f32, silk: [f32; 4], drift: Light) -> Light {
    Light { at, size, by_width: true, turn, color, power, silk: Some(silk), ..drift }
}

/// Только движение; место и цвет подставляют `glow` и `silk`
const fn drift(secs: f32, go: [f32; 2], grow: f32, twist: f32, dim: [f32; 2]) -> Light {
    Light { at: [0.0; 2], size: [1.0; 2], by_width: false, turn: 0.0, color: NONE, power: 0.0, silk: None, secs, go, grow, twist, dim }
}

const EMERALD: Theme = {
    let jade = Fill { a: hex(0x5BB69E), b: hex(0x3E917E), edge: rgba(182, 240, 226, 0.22), text: hex(0x061614) };
    let (a, b) = (drift(20.0, [-26.0, 18.0], 1.07, 2.0, [0.78, 1.0]), drift(27.0, [22.0, -20.0], 1.06, 0.0, [0.7, 1.0]));
    Theme {
        id: "emerald",
        name: "Изумруд",
        about: "Изумрудный нефрит и золото шампань",
        light: false,
        base: [hex(0x071416), hex(0x0A1D20), hex(0x061113)],
        mid: 0.5,
        deg: 170.0,
        lights: [
            glow([0.80, 0.14], [1.13, 0.40], -18.0, hex(0x3AB298), 0.26, a),
            glow([0.24, 0.88], [0.92, 0.42], 0.0, hex(0x2C9884), 0.22, b),
            silk([0.74, 0.20], [1.05, 0.56], 22.0, hex(0x46C2A6), 0.28, [0.45, 0.48, 0.30, 0.42], a),
            silk([0.26, 0.72], [1.05, 0.50], 18.0, hex(0x3CB49A), 0.22, [0.40, 0.46, 0.15, 0.40], b),
        ],
        parallax: 0.12,
        text: hex(0xEFF6F4),
        text_2: hex(0xA0C1BB),
        section: hex(0x7FA49E),
        accent: hex(0x6CC7AF),
        pane: hex(0x122A2D),
        // цвет светлее, чем в эскизе: иначе там, где фон освещён, карточка гасила бы свет, а не пропускала
        card: [rgba(27, 60, 61, 0.54), rgba(17, 43, 45, 0.62)],
        card_hi: [rgba(31, 68, 69, 0.58), rgba(20, 50, 52, 0.64)],
        edge: rgba(112, 198, 180, 0.16),
        edge_hi: rgba(118, 212, 190, 0.36),
        gloss: rgba(182, 240, 226, 0.08),
        btn: Fill { a: rgba(18, 45, 47, 0.72), b: rgba(18, 45, 47, 0.72), edge: rgba(124, 196, 180, 0.16), text: hex(0xC8DDD8) },
        btn_hi: Fill { a: rgba(74, 168, 146, 0.18), b: rgba(74, 168, 146, 0.18), edge: rgba(112, 206, 184, 0.38), text: hex(0xF2FBF9) },
        track: [rgba(9, 24, 26, 0.62), rgba(124, 196, 180, 0.16)],
        tab: jade,
        tab_glow: NONE,
        chip: jade,
        logo: Logo { bg: [rgba(22, 58, 60, 0.92), rgba(11, 34, 36, 0.95)], edge: rgba(116, 206, 186, 0.28), main: hex(0xD9F2EC), accent: hex(0xECC36E) },
        flap: jade,
        main: Main {
            stops: [hex(0xF3D793), hex(0xDBB05E), hex(0xC99846)],
            mid: 0.55,
            text: hex(0x141916),
            gloss: rgba(255, 250, 232, 0.55),
            glow: (rgba(219, 176, 94, 0.22), 4, 18),
            glow_hi: (rgba(219, 176, 94, 0.36), 5, 22),
            radius: 9.0,
            press: 0.975,
            warm: false,
        },
        star: hex(0xE9C06B),
        tint: 0.32,
        lift: 2.0,
        lift_secs: 0.26,
        btn_secs: 0.16,
        main_secs: 0.2,
        sheen: Some(Sheen { every: 8.5, secs: 1.3, curve: Curve(0.25, 0.8, 0.25, 1.0), alpha: 0.48 }),
        slide: (0.24, SLIDE),
        open: (0.26, SETTLE),
        pop_secs: 0.28,
        halo: NONE,
        refill: (5.0, 0.2, 0.025),
    }
};

const COBALT: Theme = {
    let gold = Main {
        stops: [hex(0xF8CA65), hex(0xE7A23C), hex(0xD48527)],
        mid: 0.58,
        text: hex(0x181208),
        gloss: rgba(255, 244, 212, 0.55),
        glow: (rgba(231, 162, 60, 0.28), 4, 20),
        glow_hi: (rgba(235, 168, 62, 0.40), 6, 24),
        radius: 9.0,
        press: 0.97,
        warm: true,
    };
    // белый текст на #6EA8FF из эскиза читался бы плохо: тот же синий, на шаг глубже
    let ice = Fill { a: hex(0x4876E6), b: hex(0x3F55D2), edge: rgba(188, 218, 255, 0.34), text: WHITE };
    let (a, b) = (drift(20.0, [42.0, 30.0], 1.06, 2.0, [0.78, 1.0]), drift(27.0, [-24.0, 22.0], 1.05, 0.0, [0.8, 1.0]));
    Theme {
        id: "cobalt",
        name: "Кобальт",
        about: "Кобальтовый лак и шафрановое золото",
        light: false,
        base: [hex(0x070E24), hex(0x0B193B), hex(0x060C1F)],
        mid: 0.52,
        deg: 165.0,
        lights: [
            glow([0.62, 0.36], [1.27, 0.38], -28.0, hex(0x2E6CE0), 0.24, a),
            glow([0.85, 0.15], [0.80, 0.62], 0.0, hex(0x5C94FF), 0.18, b),
            glow([0.15, 0.85], [0.80, 0.58], 0.0, hex(0x3476E8), 0.18, b),
            silk([0.66, 0.32], [1.20, 0.58], -64.0, hex(0x529CFF), 0.38, [0.45, 0.46, 0.70, 0.44], a),
        ],
        parallax: 0.16,
        text: hex(0xF1F5FC),
        text_2: hex(0xA2B7D8),
        section: hex(0x86A0C9),
        accent: hex(0x92BEFF),
        pane: hex(0x101F42),
        card: [rgba(29, 49, 94, 0.54), rgba(20, 35, 72, 0.62)],
        card_hi: [rgba(33, 55, 104, 0.58), rgba(23, 40, 80, 0.64)],
        edge: rgba(130, 174, 245, 0.19),
        edge_hi: rgba(148, 198, 255, 0.42),
        gloss: rgba(188, 218, 255, 0.12),
        btn: Fill { a: rgba(28, 48, 88, 0.62), b: rgba(28, 48, 88, 0.62), edge: rgba(136, 178, 246, 0.18), text: hex(0xD5E2F7) },
        btn_hi: Fill { a: rgba(58, 96, 172, 0.42), b: rgba(58, 96, 172, 0.42), edge: rgba(148, 198, 255, 0.42), text: hex(0xF5F9FF) },
        track: [rgba(8, 17, 40, 0.62), rgba(136, 178, 246, 0.18)],
        tab: ice,
        tab_glow: NONE,
        chip: ice,
        logo: Logo { bg: [rgba(24, 48, 102, 0.92), rgba(12, 26, 61, 0.95)], edge: rgba(136, 182, 250, 0.30), main: hex(0xDCE9FF), accent: hex(0xF4BC54) },
        flap: Fill { a: gold.stops[0], b: gold.stops[2], edge: rgba(255, 244, 212, 0.35), text: gold.text },
        main: gold,
        star: hex(0xF3BB58),
        tint: 0.32,
        lift: 0.0,
        lift_secs: 0.22,
        btn_secs: 0.16,
        main_secs: 0.22,
        sheen: Some(Sheen { every: 9.0, secs: 1.2, curve: IN_OUT, alpha: 0.30 }),
        slide: (0.24, SLIDE),
        open: (0.26, SETTLE),
        pop_secs: 0.28,
        halo: rgba(130, 186, 255, 0.14),
        refill: (6.0, 0.22, 0.035),
    }
};

const MERLOT: Theme = {
    let mint = Fill { a: hex(0x83EAD6), b: hex(0x55C9B4), edge: rgba(220, 255, 247, 0.40), text: hex(0x091C19) };
    let (a, b) = (drift(20.0, [-32.0, 14.0], 1.08, 2.0, [0.78, 1.0]), drift(27.0, [18.0, -12.0], 1.05, 0.0, [0.7, 1.0]));
    Theme {
        id: "merlot",
        name: "Гранат",
        about: "Бархатный гранат и ледяная мята",
        light: false,
        base: [hex(0x150A11), hex(0x200F19), hex(0x11080E)],
        mid: 0.52,
        deg: 170.0,
        lights: [
            glow([0.84, 0.12], [1.10, 0.40], -16.0, hex(0xB2426C), 0.26, a),
            glow([0.18, 0.82], [0.82, 0.54], 0.0, hex(0x92345C), 0.20, b),
            silk([0.78, 0.18], [1.05, 0.56], 20.0, hex(0xCC5E82), 0.29, [0.45, 0.48, 0.30, 0.42], a),
            silk([0.24, 0.74], [1.05, 0.50], 16.0, hex(0xB04E74), 0.23, [0.40, 0.46, 0.15, 0.40], b),
        ],
        parallax: 0.0,
        text: hex(0xF6EEF1),
        text_2: hex(0xBBA1AD),
        section: hex(0xAA8E9B),
        accent: hex(0x7FE0CD),
        pane: hex(0x2A1722),
        card: [rgba(60, 32, 47, 0.54), rgba(41, 22, 33, 0.62)],
        card_hi: [rgba(67, 37, 54, 0.58), rgba(47, 26, 39, 0.64)],
        edge: rgba(235, 190, 198, 0.14),
        edge_hi: rgba(244, 198, 204, 0.32),
        gloss: rgba(248, 214, 218, 0.09),
        btn: Fill { a: rgba(48, 28, 40, 0.68), b: rgba(48, 28, 40, 0.68), edge: rgba(232, 188, 196, 0.15), text: hex(0xDFCFD5) },
        btn_hi: Fill { a: rgba(56, 33, 46, 0.74), b: rgba(56, 33, 46, 0.74), edge: rgba(112, 224, 202, 0.45), text: hex(0xF2FDFB) },
        track: [rgba(22, 11, 18, 0.72), rgba(235, 190, 198, 0.14)],
        tab: mint,
        tab_glow: rgba(96, 216, 194, 0.24),
        // розовое шампанское: фильтр не спорит с мятой
        chip: Fill { a: rgba(224, 158, 146, 0.18), b: rgba(224, 158, 146, 0.18), edge: rgba(238, 178, 166, 0.48), text: hex(0xF7DDD7) },
        logo: Logo { bg: [rgba(56, 26, 44, 0.92), rgba(31, 14, 25, 0.95)], edge: rgba(238, 192, 200, 0.24), main: hex(0xF2E2E7), accent: hex(0x74DFCB) },
        flap: mint,
        main: Main {
            stops: [mint.a, hex(0x6CDAC5), mint.b],
            mid: 0.5,
            text: mint.text,
            gloss: rgba(240, 255, 251, 0.55),
            glow: (rgba(96, 216, 194, 0.26), 4, 20),
            glow_hi: (rgba(102, 224, 202, 0.42), 6, 26),
            radius: 9.0,
            press: 0.975,
            warm: false,
        },
        star: hex(0xF2BEAA),
        tint: 0.0,
        lift: 1.5,
        lift_secs: 0.24,
        btn_secs: 0.16,
        main_secs: 0.2,
        sheen: None,
        slide: (0.28, Curve(0.28, 1.15, 0.36, 1.0)),
        open: (0.25, OUT),
        pop_secs: 0.26,
        halo: NONE,
        refill: (5.0, 0.2, 0.025),
    }
};

const OPAL: Theme = {
    let pine = Fill { a: hex(0x278474), b: hex(0x1B685B), edge: rgba(255, 255, 255, 0.22), text: WHITE };
    let (a, b) = (drift(20.0, [28.0, 24.0], 1.08, 0.0, [1.0, 1.0]), drift(27.0, [-30.0, -22.0], 1.07, 0.0, [1.0, 1.0]));
    Theme {
        id: "opal",
        name: "Опал",
        about: "Опаловое стекло, хвоя и терракота — светлая тема",
        light: true,
        base: [hex(0xF3EFE7); 3],
        mid: 0.5,
        deg: 180.0,
        lights: [
            glow([0.08, 0.12], [1.05, 0.72], 0.0, hex(0x92C6B8), 0.44, a),
            glow([0.92, 0.46], [1.00, 0.68], 0.0, hex(0xF0B898), 0.44, b),
            glow([0.06, 0.96], [1.05, 0.60], 0.0, hex(0xA0CDBF), 0.40, a),
            silk([0.58, 0.55], [1.20, 0.58], -60.0, WHITE, 0.34, [0.40, 0.44, 0.60, 0.42], b),
        ],
        parallax: 0.0,
        text: hex(0x152421),
        // из эскиза #6C7A76: на цветных разводах такого серого мало
        text_2: hex(0x566460),
        section: hex(0x50605B),
        accent: hex(0x1B685B),
        pane: hex(0xFBF8F2),
        card: [rgba(255, 255, 255, 0.64), rgba(252, 250, 246, 0.56)],
        card_hi: [rgba(255, 255, 255, 0.82), rgba(255, 255, 255, 0.76)],
        edge: rgba(182, 174, 160, 0.40),
        edge_hi: rgba(160, 164, 150, 0.55),
        gloss: rgba(255, 255, 255, 0.95),
        btn: Fill { a: rgba(246, 243, 236, 0.88), b: rgba(246, 243, 236, 0.88), edge: rgba(188, 180, 166, 0.55), text: hex(0x2B3835) },
        btn_hi: Fill { a: hex(0xE8F3F0), b: hex(0xE8F3F0), edge: hex(0xA9CFC4), text: hex(0x16574C) },
        track: [rgba(255, 255, 255, 0.55), rgba(182, 174, 160, 0.45)],
        tab: pine,
        tab_glow: NONE,
        chip: pine,
        logo: Logo { bg: [WHITE, hex(0xF4F0E8)], edge: rgba(168, 160, 146, 0.38), main: hex(0x1E6F61), accent: hex(0xD9643E) },
        flap: pine,
        main: Main {
            // под текстом — уже глубокая терракота: белое на ней читается
            stops: [hex(0xE2714A), hex(0xC64F2E), hex(0xBC4827)],
            mid: 0.3,
            text: WHITE,
            gloss: rgba(255, 226, 206, 0.50),
            glow: (rgba(198, 79, 46, 0.28), 4, 14),
            glow_hi: (rgba(198, 79, 46, 0.36), 6, 20),
            radius: 14.0,
            press: 0.975,
            warm: false,
        },
        star: hex(0xD9623D),
        tint: 0.0,
        lift: 2.5,
        lift_secs: 0.28,
        btn_secs: 0.15,
        main_secs: 0.2,
        sheen: None,
        slide: (0.25, SLIDE),
        open: (0.26, SETTLE),
        pop_secs: 0.28,
        halo: NONE,
        refill: (5.0, 0.2, 0.025),
    }
};

const NEON: Theme = {
    // акцент `a` → `b`
    let (a, b, ink) = (hex(0xC6FF3D), hex(0x1FD17A), hex(0x101216));
    let (top, bottom) = (mix(hex(0x0B120E), Color32::BLACK, 0.25), mix(hex(0x08100C), Color32::BLACK, 0.25));
    let d = drift(22.0, [-24.0, 16.0], 1.06, 0.0, [0.85, 1.0]);
    let e = drift(27.0, [22.0, -18.0], 1.06, 0.0, [0.85, 1.0]);
    let on = Fill { a: veil(a, 0.22), b: veil(a, 0.16), edge: veil(a, 0.58), text: WHITE };
    let (dim1, dim2, dim3) = (mix(hex(0x7DE83A), Color32::BLACK, 0.3), mix(hex(0x00C28E), Color32::BLACK, 0.3), mix(hex(0xE8FF5A), Color32::BLACK, 0.3));
    Theme {
        id: "lime",
        name: "Неон",
        about: "Чёрный графит и неоновый лайм",
        light: false,
        base: [top, mix(top, bottom, 0.5), bottom],
        mid: 0.5,
        deg: 180.0,
        lights: [
            Light { by_width: true, ..glow([0.25, 0.0], [0.95, 0.95], 0.0, dim1, 0.26, d) },
            Light { by_width: true, ..glow([1.0, 0.10], [0.70, 0.70], 0.0, dim3, 0.12, e) },
            Light { by_width: true, ..glow([0.9, 1.0], [0.80, 0.80], 0.0, dim2, 0.20, e) },
            d, // четвёртого нет
        ],
        parallax: 0.08,
        text: hex(0xF5F5F7),
        text_2: hex(0xC2C2CA),
        section: hex(0xC2C2CA),
        accent: a,
        pane: mix(top, WHITE, 0.055),
        card: [rgba(255, 255, 255, 0.070), rgba(255, 255, 255, 0.050)],
        card_hi: [rgba(255, 255, 255, 0.095), rgba(255, 255, 255, 0.070)],
        edge: rgba(255, 255, 255, 0.070),
        edge_hi: rgba(255, 255, 255, 0.18),
        gloss: rgba(255, 255, 255, 0.06),
        btn: Fill { a: rgba(255, 255, 255, 0.075), b: rgba(255, 255, 255, 0.075), edge: rgba(255, 255, 255, 0.075), text: hex(0xF5F5F7) },
        btn_hi: Fill { a: rgba(255, 255, 255, 0.13), b: rgba(255, 255, 255, 0.13), edge: rgba(255, 255, 255, 0.20), text: WHITE },
        track: [rgba(0, 0, 0, 0.20), rgba(255, 255, 255, 0.075)],
        tab: on,
        tab_glow: NONE,
        chip: on,
        logo: Logo { bg: [rgba(30, 40, 32, 0.92), rgba(13, 19, 15, 0.95)], edge: veil(a, 0.26), main: hex(0xEEF5E6), accent: a },
        flap: Fill { a, b, edge: rgba(255, 255, 255, 0.22), text: ink },
        main: Main {
            stops: [a, mix(a, b, 0.18), mix(a, b, 0.35)],
            mid: 0.5,
            text: ink,
            gloss: rgba(255, 255, 255, 0.40),
            glow: (veil(a, 0.16), 3, 14),
            glow_hi: (veil(a, 0.28), 5, 20),
            radius: 9.0,
            press: 0.975,
            warm: false,
        },
        star: a,
        tint: 0.45,
        lift: 1.5,
        lift_secs: 0.24,
        btn_secs: 0.16,
        main_secs: 0.2,
        sheen: None,
        slide: (0.24, SLIDE),
        open: (0.26, SETTLE),
        pop_secs: 0.28,
        halo: NONE,
        refill: (5.0, 0.2, 0.025),
    }
};

/// Первая — для новых людей
pub static THEMES: [Theme; 5] = [EMERALD, COBALT, MERLOT, OPAL, NEON];

/// Метка типа: заливка и текст. Приглушённые тона — чтобы список не пестрил
pub fn kind(kind: &str, t: &Theme) -> (Color32, Color32) {
    let (dark, light) = match kind {
        "Rust" | "Flutter" => ((rgba(86, 152, 182, 0.22), 0x9FD4EA), (0xF1D7C6, 0x8C4A22)),
        "G-code" | "DWG" => ((rgba(78, 164, 172, 0.22), 0x9ADDE2), (0xCFE5E9, 0x23586A)),
        "KiCad" | "Плата" | "Sprint Layout" | "Gerber" | "Proteus" => ((rgba(64, 178, 126, 0.22), 0x8CE0B8), (0xCBE8D8, 0x1E6647)),
        "PDF" => ((rgba(206, 118, 96, 0.22), 0xEEA795), (0xF4CFC9, 0x9E3629)),
        "ESP-IDF" | "PlatformIO" | "Arduino" | "STM32Cube" | "Make" | "Код" | "Прошивка" => ((rgba(206, 146, 84, 0.22), 0xF0C691), (0xF5DEC0, 0x7D4B0E)),
        "3D" => ((rgba(142, 122, 206, 0.24), 0xCABDF3), (0xDED6F2, 0x54409A)),
        "Макет" => ((rgba(196, 170, 80, 0.20), 0xE8D690), (0xF1E6BC, 0x665409)),
        "Docs" => ((rgba(98, 132, 214, 0.24), 0xB4C8F9), (0xD3DFF6, 0x2C4C92)),
        "Фото" => ((rgba(200, 104, 148, 0.22), 0xF2B1CC), (0xF5D3E0, 0x8E3459)),
        "Папка" => return (veil(t.accent, 0.15), mix(t.accent, t.text, 0.5)),
        _ => ((rgba(150, 160, 168, 0.18), 0xC6CED4), (0xE6E3DC, 0x525C59)),
    };
    if t.light { (hex(light.0), hex(light.1)) } else { (dark.0, mix(hex(dark.1), WHITE, t.tint)) }
}

/// Получилось · внимание · ошибка · выключено
pub fn signal(t: &Theme) -> [Color32; 4] {
    if t.light {
        [hex(0x1C7449), hex(0x9C530D), hex(0xB1362A), hex(0x7B8784)]
    } else {
        [hex(0x58CF90), hex(0xF1B163), hex(0xF78B82), hex(0x8E9599)]
    }
}

/// Полупрозрачная плёнка: чуть выделить место на любом фоне. В тёмной теме светлит, в светлой — темнит
pub fn film(t: &Theme, a: u8) -> Color32 {
    if t.light { hexa(0x1B4A40, a as f32 / 255.0 * 0.62) } else { Color32::from_white_alpha(a) }
}
