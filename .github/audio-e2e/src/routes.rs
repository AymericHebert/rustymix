//! Which output Windows gives an app that asks for the default one, while RustyMix runs and after it has quit.
use crate::*;

/// A test app: `where <file>` plays silence on the default output and keeps writing down which one that is.
pub fn whereabouts(file: &str) -> Result<()> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let stream = open(&all.GetDefaultAudioEndpoint(eRender, eConsole)?, false)?;
        stream.Start()?;
        for _ in 0..600 {
            let at = [eConsole, eMultimedia, eCommunications]
                .map(|role| all.GetDefaultAudioEndpoint(eRender, role).and_then(|d| d.GetId()).map(|id| id.to_string().unwrap()));
            let at: Vec<_> = at.into_iter().map(|a| a.unwrap_or_else(|e| e.to_string())).collect();
            std::fs::write(file, at.join("\n")).unwrap();
            sleep(100);
        }
    }
    Ok(())
}

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn other0(&self) -> HRESULT;
    fn other1(&self) -> HRESULT;
    fn other2(&self) -> HRESULT;
    fn other3(&self) -> HRESULT;
    fn other4(&self) -> HRESULT;
    fn other5(&self) -> HRESULT;
    fn other6(&self) -> HRESULT;
    fn other7(&self) -> HRESULT;
    fn other8(&self) -> HRESULT;
    fn other9(&self) -> HRESULT;
    fn set_default(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
/// What choosing another output in Windows does.
fn choose(id: &str) -> Result<()> {
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9), None, CLSCTX_ALL)?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy.set_default(PCWSTR(HSTRING::from(id).as_ptr()), role).ok()?;
        }
    }
    Ok(())
}

struct Room {
    dir: PathBuf,
    mixer: PathBuf,
    /// Windows' output at the start, and the other one.
    ends: [String; 2],
}
impl Room {
    fn app(&self, name: &str, tag: &str) -> Kid {
        let exe = self.dir.join(name);
        if !exe.exists() {
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        }
        Kid(Command::new(exe).args(["where", self.dir.join(tag).to_str().unwrap()]).spawn().unwrap())
    }
    fn at(&self, tag: &str) -> String {
        sleep(400);
        let text = std::fs::read_to_string(self.dir.join(tag)).unwrap_or("nothing".into());
        let name = |id: &str| match self.ends.iter().position(|e| e == id) {
            Some(0) => "first".to_string(),
            Some(_) => "OTHER".into(),
            None => id.to_string(),
        };
        text.lines().map(name).collect::<Vec<_>>().join(" ")
    }
    fn say(&self, what: &str, tags: &[&str]) {
        println!("  {what}: {}", tags.iter().map(|t| format!("{t} [{}]", self.at(t))).collect::<Vec<_>>().join(", "));
    }
    /// RustyMix with the Game group on `output`.
    fn start(&self, output: Option<&str>) -> Kid {
        let path = self.dir.join("config.json");
        if let Some(output) = output {
            let text = format!(
                r#"{{"close_to_tray":false,"studio":{{"strips":[{{"output":{output:?}}},{{}},{{}},{{}},{{}}]}}}}"#
            );
            std::fs::write(&path, text).unwrap();
        }
        let log = std::fs::File::options().create(true).append(true).open(self.dir.join("log.txt")).unwrap();
        let mixer = Command::new(&self.mixer).env("RUSTYMIX_CONFIG_DIR", &self.dir).stderr(log).spawn().unwrap();
        sleep(6000);
        Kid(mixer)
    }
    fn quit(&self, mut mixer: Kid) {
        let id = mixer.0.id().to_string();
        let _ = Command::new("taskkill").args(["/pid", &id]).status();
        for _ in 0..50 {
            if mixer.0.try_wait().unwrap().is_some() {
                return;
            }
            sleep(100);
        }
        println!("  RustyMix did not quit");
        mixer.kill();
    }
    fn saved(&self) {
        let text = std::fs::read_to_string(self.dir.join("config.json")).unwrap_or_default();
        let at = text.find("previous_outputs").unwrap_or(0);
        println!("  saved: {}", text[at..].chars().take(700).filter(|c| !c.is_whitespace()).collect::<String>());
    }
}
fn registry(what: &str) {
    println!("--- registry, {what}");
    let out = Command::new("reg").args(["query", r"HKCU\Software\Microsoft\Multimedia\Audio", "/s"]).output().unwrap();
    println!("{}", String::from_utf8_lossy(&out.stdout));
}

pub fn run(mixer: &str) -> Result<()> {
    let dir = std::env::temp_dir().join("rustymix-routes");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let all: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let first = unsafe { all.GetDefaultAudioEndpoint(eRender, eConsole)?.GetId()?.to_string().unwrap() };
    let list = devices(eRender)?;
    list.iter().for_each(|d| println!("{} {}{}", d.1, d.0, if d.0 == first { " (Windows' output)" } else { "" }));
    let other = list.into_iter().find(|d| d.0 != first).expect("two outputs").0;
    let room = Room { dir, mixer: Path::new(mixer).canonicalize().unwrap(), ends: [first.clone(), other.clone()] };
    registry("before");

    println!("# without RustyMix");
    let a = room.app("open.exe", "open");
    room.say("Windows on first", &["open"]);
    choose(&other)?;
    room.say("Windows on OTHER", &["open"]);
    choose(&first)?;

    println!("# RustyMix with the group on OTHER");
    let (twin1, twin2) = (room.app("twin.exe", "twin1"), room.app("twin.exe", "twin2"));
    let shut = room.app("shut.exe", "shut");
    let mixer = room.start(Some(&other));
    room.say("running", &["open", "twin1", "twin2", "shut"]);
    room.saved();
    registry("while routed");
    shut.kill();
    sleep(1500);
    room.quit(mixer);
    room.say("after Quit", &["open", "twin1", "twin2"]);
    let shut = room.app("shut.exe", "shut");
    sleep(1500);
    room.say("closed before Quit, opened after", &["shut"]);
    room.saved();
    registry("after Quit");
    choose(&other)?;
    room.say("Windows on OTHER", &["open", "twin1", "twin2", "shut"]);
    choose(&first)?;
    room.say("Windows on first", &["open", "twin1", "twin2", "shut"]);

    println!("# RustyMix ended by force, then started again with the group on App device");
    let mixer = room.start(Some(&other));
    room.say("running", &["open", "shut"]);
    mixer.kill();
    room.say("ended by force", &["open", "shut"]);
    room.saved();
    let mixer = room.start(None);
    room.quit(mixer);
    room.say("started again and quit", &["open", "shut"]);
    room.saved();

    println!("# the settings are lost while apps are on OTHER");
    let mixer = room.start(Some(&other));
    mixer.kill();
    let mixer = room.start(Some(&other));
    room.quit(mixer);
    room.say("after Quit", &["open", "shut"]);
    room.saved();
    for kid in [a, twin1, twin2, shut] {
        kid.kill();
    }
    println!("{}", std::fs::read_to_string(room.dir.join("log.txt")).unwrap_or_default());
    Ok(())
}
