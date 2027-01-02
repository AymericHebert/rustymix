//! Only data from AutoEq's results tree is accepted, and what people share from Sonar, from SteelSeries' own server. No remote
//! code or other URLs.
use crate::paste;
use crate::shared::Shared;
use crate::studio::{Band, Equalizer, Filter};
use std::io::Read;
use std::time::Duration;

const ROOT: &str = "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results/";
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    path: String,
}
#[derive(Default)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub busy: bool,
    pub message: String,
}

pub fn builtins() -> Vec<Equalizer> {
    [
        ("Flat", [0.; 10]),
        ("FPS focus", [-4., -3., -1., -2., 1., 4., 5., 1., -1., 1.]),
        ("Open world", [3., 4., 2., -1., -2., 1., 2., 1., 4., 0.]),
        ("Clear voice", [-8., -6., -4., -1., 2., 4., 3., 2., 0., -2.]),
        ("Warm bass", [5., 5., 3., 0., -1., -2., 0., 1., 2., 1.]),
        ("Cinema", [5., 3., 0., -1., -2., 2., 1., 3., 3., 0.]),
        ("Studio voice", [-9., -7., -1., 2., -1., 0., 2., 3., 1., -1.]),
    ]
    .into_iter()
    .map(|(name, gains)| {
        let mut eq = Equalizer { name: name.into(), ..Default::default() };
        for (band, db) in eq.bands.iter_mut().zip(gains) {
            band.db = db;
            eq.preamp = eq.preamp.min(-db)
        }
        eq
    })
    .collect()
}

fn index(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|line| {
            let (name, tail) = line.strip_prefix("- [")?.split_once("](./")?;
            let (path, source) = tail.rsplit_once(") by ")?;
            if path.contains(['?', '#', ':', '\\'])
                || path.contains("..")
                || path.len() > 600
                || name.len() > 150
                || source.len() > 100
            {
                return None;
            }
            let model = path.rsplit('/').next()?;
            Some(Entry { name: format!("{name} · {source}"), path: format!("{path}/{model}%20ParametricEQ.txt") })
        })
        .take(15000)
        .collect()
}
fn number(s: &str, min: f32, max: f32) -> Option<f32> {
    s.parse::<f32>().ok().filter(|v| (min..=max).contains(v))
}
fn parse(name: String, text: &str) -> Option<Equalizer> {
    let mut lines = text.lines();
    let preamp = number(lines.next()?.trim().strip_prefix("Preamp: ")?.strip_suffix(" dB")?, -30., 12.)?;
    let mut eq = Equalizer { name, preamp, ..Default::default() };
    let mut count = 0;
    for line in lines.filter(|l| !l.trim().is_empty()) {
        let fields: Vec<_> = line.split_whitespace().collect();
        let ["Filter", _, "ON", kind, "Fc", hz, "Hz", "Gain", db, "dB", "Q", q] = fields.as_slice() else { return None };
        let kind = match *kind {
            "PK" => Filter::Peak,
            "LSC" => Filter::LowShelf,
            "HSC" => Filter::HighShelf,
            _ => return None,
        };
        *eq.bands.get_mut(count)? =
            Band { kind, hz: number(hz, 20., 20000.)?, db: number(db, -24., 24.)?, q: number(q, 0.1, 20.)? };
        count += 1;
    }
    (count > 0).then_some(eq)
}
/// The text at `address`. Another place it names instead is only gone to if `follow` allows that.
fn get(address: &str, limit: u64, follow: fn(&str) -> bool) -> Result<String, Trouble> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Trouble::Connection)?;
    let mut address = reqwest::Url::parse(address).map_err(|_| Trouble::Data)?;
    for _ in 0..3 {
        let response = client.get(address.clone()).send().map_err(|_| Trouble::Connection)?;
        if response.status().is_redirection() {
            let to = response.headers().get("location").and_then(|l| address.join(l.to_str().ok()?).ok());
            address = to.filter(|to| follow(to.as_str())).ok_or(Trouble::Gone)?;
            continue;
        }
        if response.status().is_client_error() {
            return Err(Trouble::Gone);
        }
        let response = response.error_for_status().map_err(|_| Trouble::Connection)?;
        let mut text = String::new();
        response.take(limit + 1).read_to_string(&mut text).map_err(|_| Trouble::Data)?;
        return if text.len() as u64 > limit { Err(Trouble::Data) } else { Ok(text) };
    }
    Err(Trouble::Gone)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Trouble {
    Connection,
    Gone,
    Data,
}

fn fetch(path: &str, limit: u64) -> Result<String, String> {
    get(&format!("{ROOT}{path}"), limit, |_| false).map_err(|e| match e {
        Trouble::Data => "Invalid AutoEq data".into(),
        _ => "AutoEq request failed. Check your connection and retry.".into(),
    })
}

/// What a Sonar link leads to (see [`paste::read`]). It waits for the answer.
pub fn shared_from_sonar(address: &str) -> Result<paste::Found, &'static str> {
    if !paste::allowed(address) {
        return Err("This link does not lead to SteelSeries");
    }
    let text = get(address, 1 << 20, paste::allowed).map_err(|e| match e {
        Trouble::Connection => "SteelSeries does not answer. Check your connection and try again",
        Trouble::Gone => "This EQ is no longer shared",
        Trouble::Data => "There is no EQ behind this link",
    })?;
    let found = paste::sonar(&text).ok_or("There is no EQ behind this link")?;
    Ok(paste::Found { from: "From a Sonar link", ..found })
}

pub fn download(shared: Shared, entry: Option<Entry>) {
    {
        let mut s = shared.lock();
        if s.catalog.busy {
            return;
        }
        s.catalog.busy = true;
        s.catalog.message = "Loading AutoEq…".into();
    }
    std::thread::spawn(move || {
        let result = (|| -> Result<String, String> {
            if let Some(e) = entry {
                let text = fetch(&e.path, 16384)?;
                let eq = parse(format!("AutoEq · {}", e.name), &text).ok_or("Unsupported AutoEq filter data")?;
                let mut s = shared.lock();
                s.config.studio.library.insert(eq.name.clone(), eq);
                s.dirty = true;
                Ok("Downloaded. Choose Apply to use this EQ.".into())
            } else {
                let entries = index(&fetch("INDEX.md", 3_000_000)?);
                if entries.is_empty() {
                    return Err("No profiles found in AutoEq index".into());
                }
                let count = entries.len();
                shared.lock().catalog.entries = entries;
                Ok(format!("{count} AutoEq profiles · search by model"))
            }
        })();
        let mut s = shared.lock();
        s.catalog.message = result.unwrap_or_else(|e| e);
        s.catalog.busy = false;
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_index_with_parentheses() {
        let list = index("- [A (B)](./Lab/A%20(B)) by Lab\n- [bad](./../evil) by x");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].path, "Lab/A%20(B)/A%20(B)%20ParametricEQ.txt");
    }
    #[test]
    fn validates_filter_files() {
        let text = "Preamp: -4.5 dB\nFilter 1: ON LSC Fc 105 Hz Gain 5.0 dB Q 0.70";
        let eq = parse("Test".into(), text).unwrap();
        assert_eq!(eq.bands[0].kind, Filter::LowShelf);
        assert_eq!(eq.bands[0].db, 5.);
        for invalid in ["NaN", "inf", "0", "-1", "99999"] {
            assert!(parse(String::new(), &text.replace("105", invalid)).is_none())
        }
        assert!(parse(String::new(), &text.replace("LSC", "unknown")).is_none());
    }
}

#[cfg(test)]
#[test]
#[ignore = "Contacts the live AutoEq catalog"]
fn arctis_import() {
    let entries = index(&fetch("INDEX.md", 3_000_000).unwrap());
    let model = entries.iter().find(|entry| entry.name.starts_with("SteelSeries Arctis 7+ ·")).unwrap();
    let text = fetch(&model.path, 16384).unwrap();
    let eq = parse(model.name.clone(), &text).expect("valid EQ");
    assert!(eq.bands.iter().any(|b| b.db != 0.));
    assert!(eq.preamp < 0.);
}
