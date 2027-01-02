//! An EQ out of copied text: a Sonar share link, the filters AutoEq and Equalizer APO write, or ten numbers.
//! Pure: what a link leads to is fetched in `profiles`.

use base64::Engine as _;
use serde_json::Value;

use crate::dsp::Coeff;
use crate::studio::{Band, Equalizer, Filter};

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Its name is empty where the text gave none.
    pub eq: Equalizer,
    pub from: &'static str,
    /// What became of its filters.
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pasted {
    Eq(Box<Found>),
    /// The address a Sonar link leads to. It is always one that [`allowed`] lets through.
    Link(String),
}

/// Where SteelSeries keeps what people share from Sonar. Nothing else is ever opened.
const SONAR: &str = "https://community-configs.steelseriescdn.com/";

pub fn allowed(address: &str) -> bool {
    address.starts_with(SONAR) && address.len() < 2000 && address.chars().all(|c| c.is_ascii_graphic())
}

pub fn read(text: &str) -> Option<Pasted> {
    if text.len() > 100_000 {
        return None;
    }
    // (signs and spaces that chat programs make of ours)
    let text = text.replace(['\u{2212}', '\u{2013}'], "-").replace(['\u{a0}', '\u{202f}'], " ");
    if let Some(address) = link(&text) {
        return Some(Pasted::Link(address));
    }
    if text.trim_start().starts_with('{') {
        return sonar(&text).map(|f| Pasted::Eq(f.into()));
    }
    filters(&text).or_else(|| graphic(&text)).or_else(|| ten(&text)).map(|f| Pasted::Eq(f.into()))
}

/// `https://www.steelseries.com/deeplink/gg/sonar/config/v1/import?url=` and the real address in base64.
fn link(text: &str) -> Option<String> {
    const START: &str = "https://www.steelseries.com/deeplink/gg/sonar/";
    let link = &text[text.find(START)?..];
    let link = link.split(|c: char| c.is_whitespace() || "<>()[]\"'*|”“’»«".contains(c)).next()?;
    let link = reqwest::Url::parse(link.trim_end_matches(['.', ',', ';', ':', '!', '?'])).ok()?;
    let (_, code) = link.query_pairs().find(|(name, _)| name == "url")?;
    // ("+" arrives as a space where the link was not escaped)
    let code = code.replace([' ', '-'], "+").replace('_', "/");
    let code = base64::engine::general_purpose::STANDARD_NO_PAD.decode(code.trim_end_matches('=')).ok()?;
    String::from_utf8(code).ok().filter(|address| allowed(address))
}

/// What Sonar saves and shares.
pub fn sonar(text: &str) -> Option<Found> {
    let root: Value = serde_json::from_str(text).ok()?;
    let places = [&root, &root["data"], &root["data"]["data"]];
    let eq = places.iter().map(|v| &v["parametricEQ"]).find(|v| v.is_object())?;
    let on = |v: &Value| v["enabled"].as_bool().unwrap_or(true);
    let number = |v: &Value| v.as_f64().map(|v| v as f32).or_else(|| v.as_str()?.parse().ok());
    let (mut bands, mut skipped) = (Vec::new(), 0);
    for f in (1..=20).map(|i| &eq[format!("filter{i}")]).filter(|f| f.is_object() && on(f) && on(eq)) {
        let kind = match f["type"].as_str().unwrap_or("peakingEQ") {
            "peakingEQ" => Filter::Peak,
            "lowShelving" => Filter::LowShelf,
            "highShelving" => Filter::HighShelf,
            _ => {
                skipped += 1;
                continue;
            }
        };
        bands.push((kind, number(&f["frequency"])?, number(&f["gain"])?, number(&f["qFactor"]).unwrap_or(0.707)));
    }
    let mut found = found("From Sonar", &bands, skipped, None)?;
    let names = [&root["metadata"]["name"], &root["data"]["name"], &root["name"]];
    found.eq.name = names.iter().find_map(|n| n.as_str()).map(name).unwrap_or_default();
    Some(found)
}

/// A name as it fits in a row.
pub fn name(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    text.trim().chars().take(60).collect::<String>().trim_end().to_string()
}

type Shape = (Filter, f32, f32, f32);

fn found(from: &'static str, all: &[Shape], skipped: usize, preamp: Option<f32>) -> Option<Found> {
    let mut all: Vec<Band> = all
        .iter()
        .filter(|(_, hz, db, q)| hz.is_finite() && db.is_finite() && q.is_finite() && *hz > 0.)
        .map(|&(kind, hz, db, q)| Band { kind, hz: hz.clamp(20., 20000.), db: db.clamp(-24., 24.), q: q.clamp(0.1, 20.) })
        .collect();
    if all.is_empty() {
        return None;
    }
    let count = all.len();
    let flat = Equalizer::default().bands;
    let (bands, mut note) = if count > flat.len() {
        let filters: Vec<_> = all.into_iter().map(Coeff::new).collect();
        (fit(|hz| filters.iter().map(|f| f.response(hz)).sum()), format!("{count} filters, drawn with 10 bands"))
    } else {
        // the rest stay flat, where nothing is yet
        while all.len() < flat.len() {
            let gap = |b: &Band| all.iter().map(|a| (a.hz / b.hz).log2().abs()).fold(f32::MAX, f32::min);
            let next = *flat.iter().max_by(|a, b| gap(a).total_cmp(&gap(b)))?;
            all.push(next);
        }
        all.sort_by(|a, b| a.hz.total_cmp(&b.hz));
        (all.try_into().ok()?, if count == 1 { "1 band".into() } else { format!("{count} bands") })
    };
    if skipped > 0 {
        note += &format!(", {skipped} of another kind left out");
    }
    let preamp = preamp.filter(|v| (-30. ..=12.).contains(v)).unwrap_or_else(|| room(&bands));
    Some(Found { eq: Equalizer { name: String::new(), bands, preamp }, from, note })
}

/// Where a curve is looked at: every sixth of an octave.
fn everywhere() -> impl Iterator<Item = f32> {
    (0..=60).map(|i| (20. * 2f32.powf(i as f32 / 6.)).min(20000.))
}

/// The preamp that keeps the loudest part of the curve where it was.
fn room(bands: &[Band; 10]) -> f32 {
    let filters = bands.map(Coeff::new);
    let top = everywhere().map(|hz| filters.iter().map(|f| f.response(hz)).sum::<f32>()).fold(0., f32::max);
    -((top * 10.).ceil() / 10.).min(30.)
}

/// Ten bands in their own places that together come close to `curve`.
fn fit(curve: impl Fn(f32) -> f32) -> [Band; 10] {
    let mut bands = Equalizer::default().bands;
    for _ in 0..40 {
        let filters = bands.map(Coeff::new);
        for band in &mut bands {
            let now: f32 = filters.iter().map(|f| f.response(band.hz)).sum();
            band.db = (band.db + 0.6 * (curve(band.hz) - now)).clamp(-24., 24.);
        }
    }
    bands.iter_mut().for_each(|b| b.db = (b.db * 10.).round() / 10.);
    bands
}

/// "-4.5", "+3", "1,000" Hz, "2,5" and "3.0dB". `hz` tells a thousand from a decimal comma.
fn number(text: &str, hz: bool) -> Option<f32> {
    let text = text.trim_end_matches(|c: char| c.is_alphabetic());
    let thousands = text.split_once(',').is_some_and(|(a, b)| a.len() <= 3 && b.len() == 3);
    let text = if text.contains('.') || (hz && thousands) { text.replace(',', "") } else { text.replace(',', ".") };
    text.parse().ok().filter(|v: &f32| v.is_finite())
}

/// `Filter 1: ON PK Fc 105 Hz Gain 5.0 dB Q 0.70`, a line for each.
fn filters(text: &str) -> Option<Found> {
    let (mut bands, mut skipped, mut preamp) = (Vec::new(), 0, None);
    for line in text.lines() {
        let line = line.to_ascii_lowercase().replace(':', " ");
        let words: Vec<_> = line.split_whitespace().collect();
        let after = |name: &str| words.iter().position(|w| *w == name).and_then(|i| words.get(i + 1)).copied();
        match words.first() {
            Some(&"preamp") => preamp = words.get(1).and_then(|w| number(w, false)),
            Some(w) if w.starts_with("filter") => {
                let (Some(kind), Some(hz)) = (after("on"), after("fc").and_then(|w| number(w, true))) else { continue };
                let kilo = after("fc").is_some_and(|w| w.ends_with("khz")) || words.contains(&"khz");
                let kind = match kind {
                    "pk" | "peq" | "modal" => Filter::Peak,
                    "ls" | "lsc" | "lsq" => Filter::LowShelf,
                    "hs" | "hsc" | "hsq" => Filter::HighShelf,
                    _ => {
                        skipped += 1;
                        continue;
                    }
                };
                let wide = after("oct").and_then(|w| number(w, false)).map(|oct| 2f32.powf(oct.clamp(0.05, 8.)));
                let q = after("q").and_then(|w| number(w, false)).or(wide.map(|r| r.sqrt() / (r - 1.))).unwrap_or(0.707);
                let db = after("gain").and_then(|w| number(w, false)).unwrap_or(0.);
                bands.push((kind, if kilo { hz * 1000. } else { hz }, db, q));
            }
            _ => {}
        }
    }
    found("From AutoEq or Equalizer APO", &bands, skipped, preamp)
}

/// `GraphicEQ: 20 -1.2; 25 -0.8; …`: only its shape counts, so the average goes.
fn graphic(text: &str) -> Option<Found> {
    let line = text.lines().find_map(|l| l.trim().get(..10).filter(|s| s.eq_ignore_ascii_case("GraphicEQ:")).map(|_| &l.trim()[10..]))?;
    let mut points: Vec<(f32, f32)> = line
        .split(';')
        .filter_map(|point| {
            let (hz, db) = point.trim().split_once(char::is_whitespace)?;
            Some((number(hz, true).filter(|hz| *hz > 0.)?, number(db.trim(), false)?))
        })
        .collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    if points.len() < 3 {
        return None;
    }
    let at = |hz: f32| match points.iter().position(|p| p.0 >= hz) {
        Some(0) => points[0].1,
        None => points[points.len() - 1].1,
        Some(i) => {
            let (a, b) = (points[i - 1], points[i]);
            a.1 + (b.1 - a.1) * (hz / a.0).ln() / (b.0 / a.0).ln()
        }
    };
    let heard: Vec<_> = everywhere().filter(|hz| (30. ..16000.).contains(hz)).map(at).collect();
    let mean = heard.iter().sum::<f32>() / heard.len() as f32;
    let bands = fit(|hz| at(hz) - mean);
    let note = format!("{} points, drawn with 10 bands", points.len());
    Some(Found { eq: Equalizer { name: String::new(), bands, preamp: room(&bands) }, from: "From AutoEq or Equalizer APO", note })
}

/// Ten levels in a row, from the lowest band to the highest.
fn ten(text: &str) -> Option<Found> {
    let row = |line: &str| -> Option<[f32; 10]> {
        let words = line.split([' ', '\t', ',', ';', '/', '|']).filter(|w| !w.is_empty() && !w.eq_ignore_ascii_case("db"));
        let level = |w: &str| {
            let w = if w.to_ascii_lowercase().ends_with("db") { &w[..w.len() - 2] } else { w };
            let plain = w.chars().all(|c| c.is_ascii_digit() || "+-.".contains(c)) && w.chars().any(|c| c.is_ascii_digit());
            if plain { w.parse::<f32>().ok() } else { None }
        };
        let words: Vec<_> = words.map(level).collect();
        // (frequencies and phone numbers are not levels)
        let mut runs = words.split(Option::is_none).map(|r| r.iter().flatten().copied().collect::<Vec<_>>());
        runs.find(|r| r.len() == 10 && r.iter().all(|v| v.abs() <= 12.))?.try_into().ok()
    };
    text.lines().find_map(|line| {
        // "-5,0 -4,0" in much of the world
        let chars: Vec<char> = line.chars().collect();
        let digit = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(char::is_ascii_digit);
        let points = |(i, c): (usize, &char)| if *c == ',' && digit(i.checked_sub(1)) && digit(Some(i + 1)) { '.' } else { *c };
        let levels = row(&chars.iter().enumerate().map(points).collect::<String>()).or_else(|| row(line))?;
        let mut bands = Equalizer::default().bands;
        bands.iter_mut().zip(levels).for_each(|(b, db)| b.db = db);
        let name = line.split(['"', '“', '”', '„', '«', '»']).nth(1).map(name).unwrap_or_default();
        Some(Found { eq: Equalizer { name, bands, preamp: room(&bands) }, from: "From ten numbers", note: "10 bands".into() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eq(text: &str) -> Found {
        match read(text) {
            Some(Pasted::Eq(found)) => *found,
            other => panic!("{text:?} gave {other:?}"),
        }
    }
    fn levels(text: &str) -> [f32; 10] {
        eq(text).eq.bands.map(|b| b.db)
    }

    #[test]
    fn ten_numbers_as_people_write_them() {
        let want = [3., 4., 2., -1., -2.5, 1., 2., 1., 4., 0.];
        for text in [
            "3 4 2 -1 -2.5 1 2 1 4 0",
            "+3, +4, +2, -1, -2.5, +1, +2, +1, +4, 0",
            "3,0 4,0 2,0 -1,0 -2,5 1,0 2,0 1,0 4,0 0,0",
            "try this: 3dB/4dB/2dB/−1dB/–2.5dB/1dB/2dB/1dB/4dB/0dB",
            "hello\nBaseDeck EQ \"Footsteps\": 3 4 2 -1 -2.5 1 2 1 4 0 dB (32 Hz to 16 kHz)",
        ] {
            assert_eq!(levels(text), want, "{text}");
        }
        assert_eq!(levels("-5,-4,0,2,1,1,1,1,1,1")[..4], [-5., -4., 0., 2.]);
        let found = eq("My EQ “Foot steps”: 3 4 2 -1 -2.5 1 2 1 4 0 dB");
        assert_eq!(found.eq.name, "Foot steps");
        assert!((-8. ..=-4.).contains(&found.eq.preamp), "{}", found.eq.preamp);
    }

    #[test]
    fn what_is_no_eq_is_not_taken_for_one() {
        for text in [
            "",
            "hello",
            "1 2 3 4 5 6 7 8 9",
            "1 2 3 4 5 6 7 8 9 10 11",
            "31 62 125 250 500 1000 2000 4000 8000 16000",
            "{}",
            "{\"a\":",
            "Filter 1: OFF PK Fc 100 Hz Gain 3 dB Q 1",
            "GraphicEQ: 20",
            "ééééééééé",
            "https://www.steelseries.com/deeplink/gg/sonar/config/v1/import?url=",
            "https://www.steelseries.com/deeplink/gg/sonar/config/v1/import?url=%%%",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
        assert_eq!(read(&"1 2 3 4 5 6 7 8 9 9 ".repeat(20000)), None);
    }

    #[test]
    fn filters_go_to_bands_and_the_rest_stays_flat() {
        let found = eq("Preamp: -4.5 dB\nFilter 1: ON LSC Fc 105 Hz Gain 5.0 dB Q 0.70\nFilter 2: ON PK Fc 2,500 Hz Gain -3,5 dB Q 1.41\n\
                        Filter 3: ON PK Fc 8 kHz Gain 2 dB BW Oct 1\nFilter 4: ON HP Fc 30 Hz\nFilter 5: OFF PK Fc 30 Hz Gain 9 dB Q 1");
        let set: Vec<_> = found.eq.bands.iter().filter(|b| b.db != 0.).map(|b| (b.kind, b.hz, b.db)).collect();
        assert_eq!(set, [(Filter::LowShelf, 105., 5.), (Filter::Peak, 2500., -3.5), (Filter::Peak, 8000., 2.)]);
        assert!(found.eq.bands.windows(2).all(|b| b[0].hz <= b[1].hz));
        assert!((found.eq.bands.iter().find(|b| b.hz == 8000.).unwrap().q - 1.414).abs() < 0.01);
        assert_eq!((found.eq.preamp, found.note.as_str()), (-4.5, "3 bands, 1 of another kind left out"));
        // every number out of reach is brought back into it
        let found = eq("Filter: ON PK Fc 99999 Hz Gain 900 dB Q 900");
        assert!(found.eq.bands.iter().all(|b| b.hz <= 20000. && b.db <= 24. && b.q <= 20.) && found.eq.preamp >= -30.);
    }

    #[test]
    fn more_than_ten_filters_are_drawn_with_ten() {
        let lines: String = (0..14).map(|i| format!("Filter {i}: ON PK Fc {} Hz Gain {} dB Q 1.4\n", 40 * 3i32.pow(i / 3) + i as i32, i % 4)).collect();
        let found = eq(&lines);
        assert!(found.note.starts_with("14 filters"));
        let sum = |bands: &[Band], hz| bands.iter().map(|b| Coeff::new(*b).response(hz)).sum::<f32>();
        let all: Vec<_> = (0..14)
            .map(|i| Band { kind: Filter::Peak, hz: (40 * 3i32.pow(i / 3) + i as i32) as f32, db: (i % 4) as f32, q: 1.4 })
            .collect();
        for hz in Equalizer::default().bands.map(|b| b.hz) {
            let (got, want) = (sum(&found.eq.bands, hz), sum(&all, hz));
            assert!((got - want).abs() < 0.5, "{hz} Hz: {got} for {want}");
        }
    }

    #[test]
    fn a_graphic_eq_keeps_its_shape() {
        let found = eq("GraphicEQ: 20 6; 100 6; 1000 0; 10000 -6; 20000 -6");
        let db = found.eq.bands.map(|b| b.db);
        assert!(db[1] > 2. && db[8] < -2., "{db:?}");
    }

    #[test]
    fn a_sonar_link_leads_only_to_steelseries() {
        let link = |address: &str| {
            let code = base64::engine::general_purpose::STANDARD.encode(address);
            format!("look at <https://www.steelseries.com/deeplink/gg/sonar/config/v1/import?url={code}>, it is good.")
        };
        let good = "https://community-configs.steelseriescdn.com/v1/2f0c8a1e-abc";
        assert_eq!(read(&link(good)), Some(Pasted::Link(good.into())));
        assert_eq!(read(&link(good).replace('=', "%3D")), None, "only the first = belongs to the link");
        for bad in [
            "http://community-configs.steelseriescdn.com/v1/a",
            "https://community-configs.steelseriescdn.com.evil.example/v1/a",
            "https://community-configs.steelseriescdn.com@evil.example/",
            "https://evil.example/https://community-configs.steelseriescdn.com/",
            "file:///c:/windows/win.ini",
        ] {
            assert_eq!(read(&link(bad)), None, "{bad}");
        }
    }

    #[test]
    fn what_sonar_shares() {
        let filter = |kind: &str, hz: u32, db: f32| format!(r#"{{"enabled":true,"type":"{kind}","frequency":{hz},"gain":{db},"qFactor":0.9}}"#);
        let text = format!(
            r#"{{"metadata":{{"name":"Night\u0007 raid"}},"data":{{"data":{{"parametricEQ":{{"enabled":true,"filter1":{},"filter2":{},"filter3":{},"filter4":{{"enabled":false}}}}}}}}}}"#,
            filter("lowShelving", 64, 4.),
            filter("peakingEQ", 3000, -2.),
            filter("lowPass", 16000, 0.)
        );
        let found = eq(&text);
        assert_eq!(found.eq.name, "Night raid");
        assert_eq!(found.eq.bands.iter().filter(|b| b.db != 0.).count(), 2);
        assert_eq!(found.note, "2 bands, 1 of another kind left out");
    }
}
