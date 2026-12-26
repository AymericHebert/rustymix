//! Which output Windows gives an app that asks for the default one, while RustyMix runs and after it has quit.
use crate::*;

/// A test app: `where <file>` plays silence on the default output and keeps writing down which one that is.
pub fn whereabouts(file: &str) -> Result<()> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let at = |role| all.GetDefaultAudioEndpoint(eRender, role).and_then(|d| d.GetId()).map(|id| id.to_string().unwrap());
        let start = || {
            let stream = open(&all.GetDefaultAudioEndpoint(eRender, eConsole)?, false)?;
            stream.Start()?;
            Ok::<_, Error>(stream)
        };
        let mut stream = None;
        for i in 0..900 {
            if stream.is_none() {
                match start() {
                    Ok(s) => stream = Some(s),
                    Err(e) => println!("     {file}: no sound on {:?} at try {i}: {:?}", at(eConsole), e.code()),
                }
            }
            let ends = [eConsole, eMultimedia, eCommunications].map(|r| at(r).unwrap_or_else(|e| e.to_string()));
            std::fs::write(file, ends.join("\n")).unwrap();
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
    failed: usize,
}
impl Room {
    fn app(&self, name: &str) -> Kid {
        let exe = self.dir.join(name);
        if !exe.exists() {
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        }
        let _ = std::fs::remove_file(exe.with_extension("txt"));
        let kid = Kid(Command::new(&exe).args(["where", exe.with_extension("txt").to_str().unwrap()]).spawn().unwrap());
        sleep(1000);
        kid
    }
    /// All of `apps` have to be on `end`.
    fn check(&mut self, what: &str, apps: &[&str], end: usize) {
        sleep(500);
        for app in apps {
            let text = std::fs::read_to_string(self.dir.join(app).with_extension("txt")).unwrap_or_default();
            let ok = text.lines().count() == 3 && text.lines().all(|l| l == self.ends[end]);
            println!("{} {what}: {app}{}", if ok { "ok  " } else { "FAIL" }, if ok { String::new() } else { format!(" is on {text:?}") });
            self.failed += !ok as usize;
        }
    }
    /// Runs RustyMix as it was, or with new settings and the Game group on `output`.
    fn start(&self, output: Option<&str>) -> Kid {
        if let Some(output) = output {
            let strips = format!(r#"[{{"output":{output:?}}},{{}},{{}},{{}},{{}}]"#);
            let text = format!(r#"{{"close_to_tray":false,"studio":{{"strips":{strips}}}}}"#);
            std::fs::write(self.dir.join("config.json"), text).unwrap();
        }
        let log = std::fs::File::options().create(true).append(true).open(self.dir.join("log.txt")).unwrap();
        let mixer = Command::new(&self.mixer).env("RUSTYMIX_CONFIG_DIR", &self.dir).stderr(log).spawn().unwrap();
        sleep(5000);
        Kid(mixer)
    }
    /// Closes the window, which ends RustyMix when it does not stay in the notification area.
    fn close(&mut self, mut mixer: Kid) {
        let _ = Command::new("taskkill").args(["/pid", &mixer.0.id().to_string()]).stdout(Stdio::null()).status();
        for _ in 0..60 {
            if mixer.0.try_wait().unwrap().is_some() {
                return;
            }
            sleep(100);
        }
        println!("FAIL RustyMix did not quit");
        self.failed += 1;
        mixer.kill();
    }
}

pub fn run(mixer: &str) -> Result<()> {
    let dir = std::env::temp_dir().join("rustymix-routes");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let list = devices(eRender)?;
    list.iter().for_each(|d| println!("{}", d.1));
    // (that is the first cable once more, which cannot play on both)
    let mut ends = list.into_iter().filter(|d| !d.1.contains("16ch")).map(|d| d.0);
    let ends = [ends.next().expect("an output"), ends.next().expect("two outputs")];
    let [a, b] = ends.clone();
    let mut room = Room { dir, mixer: Path::new(mixer).canonicalize().unwrap(), ends, failed: 0 };
    choose(&a)?;

    // (two programs of the same name, as an app and its updater's older copy)
    let all = ["open.exe", "shut.exe", "one/twin.exe", "two/twin.exe"];
    let mut kids: Vec<_> = all.iter().map(|n| room.app(n)).collect();
    room.check("before", &all, 0);

    for i in [3, 1] {
        kids.remove(i).kill();
    }
    sleep(1500);
    kids.insert(1, room.app(all[1]));
    kids.insert(3, room.app(all[3]));
    room.check("closed and opened without RustyMix", &all, 0);

    for round in ["first", "second"] {
        println!("# {round} time");
        let mixer = room.start((round == "first").then_some(&b));
        room.check("RustyMix sends them to the other output", &all, 1);
        for i in [3, 1] {
            kids.remove(i).kill();
        }
        sleep(1500);
        room.close(mixer);
        room.check("RustyMix has quit", &["open.exe", "one/twin.exe"], 0);
        kids.insert(1, room.app(all[1]));
        kids.insert(3, room.app(all[3]));
        room.check("closed before that, opened after", &["shut.exe", "two/twin.exe"], 0);
        choose(&b)?;
        room.check("the other output chosen in Windows", &all, 1);
        choose(&a)?;
        room.check("and back", &all, 0);
    }

    println!("# ended by force, and quit the next time");
    let mixer = room.start(None);
    room.check("RustyMix sends them to the other output", &all, 1);
    mixer.kill();
    kids.remove(1).kill();
    let mixer = room.start(None);
    room.close(mixer);
    kids.insert(1, room.app(all[1]));
    room.check("RustyMix has quit", &all, 0);

    println!("# closed, and Windows started again, before RustyMix quits");
    let mixer = room.start(None);
    room.check("RustyMix sends them to the other output", &all, 1);
    mixer.kill();
    kids.drain(..).for_each(Kid::kill);
    // (as far as sound goes)
    let _ = Command::new("powershell").args(["-Command", "Restart-Service audiosrv -Force"]).status();
    sleep(3000);
    let mixer = room.start(None);
    room.close(mixer);
    kids.extend(all.iter().map(|n| room.app(n)));
    room.check("RustyMix has quit", &all, 0);

    kids.into_iter().for_each(Kid::kill);
    println!("{}", std::fs::read_to_string(room.dir.join("log.txt")).unwrap_or_default());
    if room.failed > 0 {
        println!("FAILED: {}", room.failed);
        std::process::exit(1);
    }
    println!("all good");
    Ok(())
}
