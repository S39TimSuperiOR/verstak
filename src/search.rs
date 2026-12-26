//! Поиск по именам: что подошло и насколько хорошо.
//!
//! Файлы часто названы транслитом («ramka_kompyutera.stl»), а набирают по-русски — поэтому каждое имя
//! сравнивается ещё и в виде латинского «скелета», где «ступица» и «stupitsa» одинаковы.
//! Забыл переключить раскладку («hfvrf» вместо «рамка») — тоже найдётся.

use std::time::{Duration, SystemTime};

/// Нижний регистр, ё→е, разделители → пробел
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ё' => out.push('е'),
            c if c.is_alphanumeric() => out.push(c),
            _ if out.ends_with(' ') || out.is_empty() => {}
            _ => out.push(' '),
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Латинский «скелет» уже нормализованной строки: разные способы транслита сводятся к одному.
fn skeleton(norm: &str) -> String {
    // сначала всё — латиницей, и только потом общие правила: «датчик» и «datchik» идут одним путём
    let all: Vec<char> = norm.chars().collect();
    let digit = |i: usize| all.get(i).is_some_and(|c| c.is_ascii_digit());
    let mut src: Vec<char> = Vec::with_capacity(all.len() + 8);
    for (i, &c) in all.iter().enumerate() {
        let latin = match c {
            // размер «100х60»: знак набирают и русской буквой, и латинской
            'х' | 'x' if i > 0 && digit(i - 1) && digit(i + 1) => "×",
            'u' if i > 0 && all[i - 1] == 'q' => "v", // «aqua» — «аква»
            'а' => "a", 'б' => "b", 'в' | 'w' => "v", 'г' => "g", 'д' => "d", 'е' | 'э' => "e", 'ж' => "zh", 'з' => "z",
            'и' => "i", 'й' | 'ы' => "y", 'к' | 'q' => "k", 'л' => "l", 'м' => "m", 'н' => "n", 'о' => "o", 'п' => "p",
            'р' => "r", 'с' => "s", 'т' => "t", 'у' => "u", 'ф' => "f", 'х' => "kh", 'ц' => "ts", 'ч' => "ch", 'ш' => "sh",
            'щ' => "shch", 'ъ' | 'ь' => "", 'ю' => "yu", 'я' => "ya", 'x' => "ks",
            c => {
                src.push(c);
                continue;
            }
        };
        src.extend(latin.chars());
    }

    // сочетания — от длинных к коротким
    const PAIRS: &[(&str, &str)] = &[
        ("shch", "sh"), ("shh", "sh"), ("sch", "sh"), ("sh", "sh"), ("tch", "ch"), ("ch", "ch"), ("zh", "j"), ("kh", "h"),
        ("tts", "c"), ("ts", "c"), ("tc", "c"), ("ck", "k"), ("ph", "f"),
    ];
    let soft = |c: &char| matches!(c, 'i' | 'y' | 'j');
    let mut out = String::with_capacity(src.len());
    // двойные буквы не различаем: «рассеиватель» = «raseivatel»
    let mut push = |s: &str| {
        for c in s.chars() {
            if !(out.ends_with(c) && c.is_ascii_alphabetic()) {
                out.push(c);
            }
        }
    };
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        if let Some((from, to)) = PAIRS.iter().find(|(from, _)| rest.iter().take(from.len()).copied().eq(from.chars())) {
            push(to);
            i += from.len();
            continue;
        }
        // мягкие гласные пишут по-разному: «я» — ya, ja, ia; «ё» — yo, jo
        let n = rest.iter().take_while(|c| soft(c)).count();
        match rest.get(n) {
            Some('a' | 'e' | 'u') if n > 0 => {
                i += n;
                continue;
            }
            Some('o') if n > 0 && rest[n - 1] != 'i' => {
                push("e");
                i += n + 1;
                continue;
            }
            _ => {}
        }
        match rest[0] {
            'y' => push("i"),
            // «stojka»: j после гласной — это й
            'j' if i > 0 && "aeiouy".contains(src[i - 1]) => push("i"),
            c => push(c.encode_utf8(&mut [0; 4])),
        }
        i += 1;
    }
    out
}

/// В английских словах на месте «к» стоит c: «controller», «camera». Здесь это одна буква (а «ch» — по-прежнему ч)
fn hard(skel: &str) -> String {
    let mut out = String::with_capacity(skel.len());
    let mut chars = skel.chars().peekable();
    while let Some(c) = chars.next() {
        let c = if c == 'c' && chars.peek() != Some(&'h') { 'k' } else { c };
        if !(c == 'k' && out.ends_with('k')) {
            out.push(c);
        }
    }
    out
}

const LAT: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
const CYR: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";

/// То же самое, набранное в другой раскладке: «hfvrf» → «рамка», «ыед» → «stl»
fn other_layout(s: &str) -> Option<String> {
    let low = s.to_lowercase();
    let (from, to) = if low.chars().any(|c| CYR.contains(c)) { (CYR, LAT) } else { (LAT, CYR) };
    let out: String = low.chars().map(|c| from.chars().position(|x| x == c).and_then(|i| to.chars().nth(i)).unwrap_or(c)).collect();
    (out != low).then_some(out)
}

/// Имя, подготовленное к поиску (считается один раз при сканировании)
#[derive(Debug, Clone, Default)]
pub struct Key {
    norm: String,
    skel: String,
    /// `hard` от скелета; пусто — такой же
    hard: String,
}

impl Key {
    pub fn new(s: &str) -> Self {
        let norm = norm(s);
        let skel = skeleton(&norm);
        let mut hard = hard(&skel);
        if hard == skel {
            hard = String::new();
        }
        Self { norm, skel, hard }
    }
}

struct Word {
    norm: String,
    skel: String,
    hard: String,
    /// то же слово в другой раскладке
    other: Option<(String, String)>,
}

/// Разобранный запрос: каждое слово должно найтись — в имени или хотя бы в пути, типе, клиенте
pub struct Query {
    words: Vec<Word>,
    /// «сегодня», «вчера», «неделя» — ограничение по дате
    since: Option<SystemTime>,
}

fn since_word(w: &str, now: SystemTime) -> Option<SystemTime> {
    use chrono::{DateTime, Local, TimeZone};
    let days = match w {
        "сегодня" => 0,
        "вчера" => 1,
        "неделя" | "неделю" | "неделе" => 7,
        "месяц" | "месяце" => 30,
        _ => return None,
    };
    let local: DateTime<Local> = now.into();
    let start = (local - chrono::Duration::days(days)).date_naive().and_hms_opt(0, 0, 0)?;
    Some(Local.from_local_datetime(&start).earliest()?.into())
}

/// Насколько хорошо слово подходит к строке: начало имени > начало слова > середина
fn place(hay: &str, needle: &str) -> i32 {
    if needle.is_empty() {
        return 0;
    }
    let mut best = 0;
    for (i, _) in hay.match_indices(needle) {
        let end = i + needle.len();
        let whole_end = hay[end..].chars().next().is_none_or(|c| c == ' ');
        let s = if i == 0 {
            80
        } else if hay[..i].ends_with(' ') {
            62
        } else {
            40
        };
        best = best.max(s + if whole_end { 8 } else { 0 });
    }
    best
}

impl Word {
    fn score_in(&self, k: &Key) -> i32 {
        let mut best = place(&k.norm, &self.norm);
        // «скелет» — с трёх букв; короче он совпадает с чем попало, поэтому только слово целиком: «ось» — os, «м3» — m3
        let len = self.skel.chars().count();
        if len >= 3 || (len > 0 && k.skel.split(' ').any(|w| w == self.skel)) {
            best = best.max(place(&k.skel, &self.skel) - 6);
        }
        if best <= 0 && len >= 4 {
            best = place(if k.hard.is_empty() { &k.skel } else { &k.hard }, &self.hard) - 10;
        }
        if let Some((n, s)) = &self.other {
            best = best.max(place(&k.norm, n) - 12);
            // догадка о раскладке поверх транслита — с четырёх: «bom» — это не «кр-ышь-ка»
            if s.chars().count() >= 4 {
                best = best.max(place(&k.skel, s) - 14);
            }
        }
        best.max(0)
    }
}

impl Query {
    pub fn new(q: &str) -> Self {
        Self::at(q, SystemTime::now())
    }

    fn at(q: &str, now: SystemTime) -> Self {
        let mut since = None;
        let mut words = Vec::new();
        for raw in q.split_whitespace() {
            if let Some(t) = since_word(&raw.to_lowercase(), now) {
                since = Some(t);
                continue;
            }
            // «корпус_v2» — это два слова; раскладку проверяем по слову целиком: в «ntcn» разделителей нет
            for part in norm(raw).split(' ').filter(|p| !p.is_empty()) {
                let skel = skeleton(part);
                words.push(Word { norm: part.to_string(), hard: hard(&skel), skel, other: None });
            }
            if let Some(o) = other_layout(raw) {
                let n = norm(&o);
                if !n.is_empty() && !n.contains(' ') && norm(raw).split(' ').count() == 1 {
                    if let Some(w) = words.last_mut() {
                        w.other = Some((n.clone(), skeleton(&n)));
                    }
                }
            }
        }
        Self { words, since }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.since.is_none()
    }

    /// Подходит ли: `name` — само имя, `context` — путь, проект, тип. None — не подходит.
    /// Больше — лучше; свежие при равенстве выше.
    pub fn score(&self, name: &Key, context: &Key, at: Option<SystemTime>) -> Option<i32> {
        if let Some(since) = self.since {
            if at.is_none_or(|t| t < since) {
                return None;
            }
        }
        let mut sum = 0;
        for w in &self.words {
            let n = w.score_in(name);
            sum += if n > 0 { n } else if w.score_in(context) > 0 { 14 } else { return None };
        }
        let avg = if self.words.is_empty() { 0 } else { sum / self.words.len() as i32 };
        Some(avg + freshness(at))
    }

    /// Хоть одно слово нашлось в самом имени, а не только в пути (для «робот» это проект, а не все его файлы)
    pub fn in_name(&self, name: &Key) -> bool {
        self.words.is_empty() || self.words.iter().any(|w| w.score_in(name) > 0)
    }

    /// Куски `text`, совпавшие с запросом буквально, — для подсветки (байтовые границы)
    pub fn highlights(&self, text: &str) -> Vec<std::ops::Range<usize>> {
        // подсвечиваем только то, что видно глазами: без транслита и раскладки
        let low = text.to_lowercase();
        if low.len() != text.len() {
            return Vec::new(); // длина поменялась — границы символов не совпадут
        }
        let mut out: Vec<std::ops::Range<usize>> = Vec::new();
        for w in &self.words {
            if let Some(i) = low.find(&w.norm) {
                out.push(i..i + w.norm.len());
            }
        }
        out.sort_by_key(|r| r.start);
        let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
        for r in out {
            match merged.last_mut() {
                Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
                _ => merged.push(r),
            }
        }
        merged
    }
}

fn freshness(at: Option<SystemTime>) -> i32 {
    let Some(age) = at.and_then(|t| SystemTime::now().duration_since(t).ok()) else { return 0 };
    const DAY: Duration = Duration::from_secs(86_400);
    match age {
        a if a < DAY => 14,
        a if a < 7 * DAY => 9,
        a if a < 30 * DAY => 5,
        a if a < 180 * DAY => 2,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(q: &str, name: &str) -> Option<i32> {
        Query::new(q).score(&Key::new(name), &Key::default(), None)
    }

    #[test]
    fn russian_query_finds_translit_names() {
        for (q, name) in [
            ("рамка", "OB3.05.02_ramka_kompyutera.stl"),
            ("компьютера", "OB3.05.02_ramka_kompyutera.stl"),
            ("ступица", "OB3.02.05_stupitsa.stp"),
            ("щека", "OB3.02.02_shcheka.stp"),
            ("днище", "OB3.04.05_dnishche.stp"),
            ("рычаг наруж", "OB3.02.04_rychag_naruzh.stp"),
            ("рассеиватель", "OB3.04.09_rasseivatel_A_2sht.stl"),
            ("чертежи", "OB3.01_povorotny_uzel_chertezhi.pdf"),
            ("поворотный узел", "OB3.01_povorotny_uzel_chertezhi.pdf"),
            ("печать", "pechat"),
            ("стойка", "stojka_v2.stl"),
            ("ящик", "yashchik.3mf"),
        ] {
            assert!(hit(q, name).is_some(), "«{q}» должно найти {name}: {} / {}", skeleton(&norm(q)), skeleton(&norm(name)));
        }
        // и наоборот: латиницей — русское имя
        assert!(hit("korpus", "Корпус датчика.stl").is_some());
        assert!(hit("naklejki", "наклейки_qr_cdr").is_some());
        assert!(hit("насос", "OB3.05.02_ramka_kompyutera.stl").is_none());
    }

    /// Слово четырьмя обычными способами: попроще, с «kh/ts/shch», как в паспорте и с «j»
    fn spellings(word: &str) -> [String; 4] {
        const WAYS: [[&str; 13]; 4] = [
            ["e", "zh", "y", "h", "c", "ch", "sh", "sch", "", "y", "e", "yu", "ya"],
            ["yo", "zh", "y", "kh", "ts", "ch", "sh", "shch", "", "y", "e", "yu", "ya"],
            ["e", "zh", "i", "kh", "ts", "ch", "sh", "shch", "ie", "y", "e", "iu", "ia"],
            ["jo", "zh", "j", "h", "c", "ch", "sh", "shh", "", "y", "e", "ju", "ja"],
        ];
        WAYS.map(|way| {
            let letter = |c: char| match ("абвгдезиклмнопрстуф".find(c), "ёжйхцчшщъыэюя".chars().position(|x| x == c)) {
                (Some(i), _) => "abvgdeziklmnoprstuf"[i / 2..=i / 2].to_string(),
                (_, Some(i)) => way[i].to_string(),
                _ => String::new(), // мягкий знак
            };
            word.chars().map(letter).collect()
        })
    }

    #[test]
    fn any_transliteration_is_found() {
        const WORDS: &str = "адаптер аккумулятор антенна батарея блок болт вал вариант ввод верхний вентилятор винт втулка выключатель вырез \
            гайка датчик дверца держатель деталь диаметр диод дисплей документация ёмкость заглушка задний защёлка зарядка инструкция кабель \
            камера клапан ключ кнопка колесо компьютер контроллер корпус кронштейн крышка линия малый маховик материал механизм микросхема муфта \
            наклейка накладка насос нижний новый ножка объектив основание отсек отвёртка палец передний переходник петля печать пластина плата \
            площадка подшипник подъёмник поворотный подставка преобразователь прокладка пружина радиатор разъём рассеиватель редуктор решётка \
            розетка ручка рычаг светодиод сборка синий соединение спецификация станция стойка ступица схема счётчик тест торец уголок узел \
            уплотнитель усилитель фильтр фланец хомут цапфа цепь цилиндр чертёж чехол шайба шарнир шестерня шкив шпилька щека щётка щит \
            экран энкодер этикетка юбка ящик ось";
        let mut missed = Vec::new();
        for word in WORDS.split_whitespace() {
            for s in spellings(word) {
                if hit(word, &format!("{s}_v2.stl")).is_none() || hit(&s, &format!("{word}.m3d")).is_none() {
                    missed.push(format!("{word} — {s}"));
                }
            }
        }
        assert!(missed.is_empty(), "не найдено {}: {}", missed.len(), missed.join(", "));
    }

    #[test]
    fn english_spelling_is_found_too() {
        for (q, name) in [
            ("контроллер", "controller_v2.kicad_pcb"),
            ("коннектор", "connector.stl"),
            ("камера", "camera_mount.stl"),
            ("сканер", "scanner base.step"),
            ("энкодер", "encoder.step"),
            ("аква", "aquarium_lid.stl"),
            ("аквариум", "aquarium_lid.stl"),
            ("ликвид", "liquid_cooling.pdf"),
            ("connector", "Коннектор.m3d"),
            // размеры и резьба русскими буквами
            ("100х60", "box_100x60x25.stl"),
            ("м3", "vint_m3.stl"),
            ("м3х20", "vint_m3x20.stl"),
        ] {
            assert!(hit(q, name).is_some(), "«{q}» должно найти {name}: {} / {}", skeleton(&norm(q)), skeleton(&norm(name)));
        }
        for (q, name) in [("ось", "nanos.stl"), ("кот", "cotton.stl"), ("м3", "arm32.stl"), ("кертеж", "chertezh.pdf"), ("датчик", "data_sheet.pdf")] {
            assert!(hit(q, name).is_none(), "«{q}» не должно находить {name}");
        }
        assert!(hit("контроллер", "kontroller.stl") > hit("контроллер", "controller.stl"), "своё написание выше похожего");
    }

    #[test]
    fn wrong_keyboard_layout() {
        assert!(hit("hfvrf", "ramka.stl").is_some(), "«рамка» в английской раскладке");
        assert!(hit("ыед", "cup.stl").is_some(), "stl в русской раскладке");
        assert!(hit("rjhgec", "корпус.m3d").is_some());
        assert!(hit("ghbdtn", "ramka.stl").is_none());
    }

    #[test]
    fn better_matches_rank_higher() {
        let start = hit("case", "case_base.stl").unwrap();
        let word = hit("case", "amydor_counter_case.a3d").unwrap();
        let inside = hit("case", "showcase2.stl").unwrap();
        assert!(start > word && word > inside, "{start} {word} {inside}");
        // совпадение в пути слабее совпадения в имени
        let in_path = Query::new("case").score(&Key::new("lid.stl"), &Key::new("amydor_counter_case export"), None).unwrap();
        assert!(inside > in_path);
        // при прочих равных свежий файл выше
        let q = Query::new("lid");
        let now = SystemTime::now();
        let old = now - Duration::from_secs(400 * 86_400);
        assert!(q.score(&Key::new("lid.stl"), &Key::default(), Some(now)) > q.score(&Key::new("lid.stl"), &Key::default(), Some(old)));
    }

    #[test]
    fn all_words_and_any_order() {
        assert!(hit("base case", "case_base.stl").is_some());
        assert!(hit("case крышка", "case_base.stl").is_none());
        let ctx = Key::new("06_3D_Print amydor_counter_case");
        assert!(Query::new("amydor stl").score(&Key::new("case_base.stl"), &ctx, None).is_some());
        assert!(Query::new("  ").is_empty());
        assert!(hit("V7.0", "STM32 PROG V7.0").is_some(), "точка в запросе — разделитель");
    }

    #[test]
    fn date_words() {
        let now = SystemTime::now();
        let q = Query::new("stl сегодня");
        assert!(q.score(&Key::new("a.stl"), &Key::default(), Some(now)).is_some());
        assert!(q.score(&Key::new("a.stl"), &Key::default(), Some(now - Duration::from_secs(3 * 86_400))).is_none());
        assert!(q.score(&Key::new("a.stl"), &Key::default(), None).is_none());
        assert!(!Query::new("вчера").is_empty());
    }

    #[test]
    fn highlight_ranges_are_char_safe() {
        let q = Query::new("рам ка");
        let t = "Рамка компьютера.stl";
        let r = q.highlights(t);
        assert_eq!(r.len(), 1, "соседние куски сливаются");
        assert_eq!(&t[r[0].clone()], "Рамка");
        assert!(Query::new("ramka").highlights("Рамка").is_empty());
    }
}
