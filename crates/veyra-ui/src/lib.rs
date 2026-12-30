mod art;
mod screens;
mod tray;
use art::Art;
use iced::{
    Alignment::Center,
    Color, Element, Fill, Font, Size, Subscription, Theme, color, font, keyboard,
    widget::{
        button, canvas, column, container, responsive, row, scrollable, space, stack, text,
        text_input,
    },
};
use iced::{Task, window};
use std::time::Duration;
use veyra_core::Profile;
use veyra_ipc::{Phase, Reply, Request, Session, query};

const BG: Color = color!(0x101316);
const PANEL: Color = color!(0x1a1f24);
const FG: Color = color!(0xf4f4f5);
const MUTED: Color = color!(0xa2adb7);
const LINE: Color = color!(0x30373f);
const MINT: Color = color!(0x42e8b4);
const BLUE: Color = color!(0x82adff);

const RED: Color = color!(0xff7984);
const BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..Font::with_name("Lato")
};
type View = Element<'static, Msg>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Page {
    #[default]
    Home,
    Stats,
    Settings,
}
const PAGES: [Page; 3] = [Page::Home, Page::Stats, Page::Settings];
impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Home => "Главная",
            Self::Stats => "Статистика",
            Self::Settings => "Настройки",
        }
    }
}
#[derive(Debug, Clone)]
enum Msg {
    Go(Page),
    Address(String),
    Location(String),
    Save,
    Clear,
    Choose,
    Chosen(Result<Option<std::path::PathBuf>, String>),
    Connect,
    Disconnect,
    Reset,
    Tray(bool),
    Show,
    Close(window::Id),
    Exit,
    Refresh(bool),
    Received(u64, Result<Reply, String>),
    Reload,
    Key(keyboard::key::Named),
    Ignore,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Service {
    #[default]
    Starting,
    Online,
    Offline(String),
    Unreadable(String),
}

#[derive(Default)]
struct App {
    page: Page,
    tray: bool,
    imported: bool,
    session: Session,
    rates: std::collections::VecDeque<[f32; 2]>,
    last_sample: Option<(std::time::Instant, u64, u64)>,
    service: Service,
    profile: Option<Profile>,
    draft: Profile,
    dirty: bool,
    conflict: bool,
    error: Option<String>,
    generation: u64,
    writing: bool,
    pending: bool,
}

impl App {
    fn new() -> (Self, Task<Msg>) {
        let mut app = Self::default();
        let task = app.request(Request::Overview, true);
        (app, task)
    }
    fn request(&mut self, req: Request, launch: bool) -> Task<Msg> {
        self.generation += 1;
        let id = self.generation;
        self.writing = !matches!(req, Request::Overview);
        self.pending = true;
        Task::perform(query(req, launch), move |result| {
            Msg::Received(
                id,
                result.map_err(|e| match e.kind() {
                    std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound => {
                        "Служба не запущена. Нажмите «Повторить», чтобы запустить её.".to_owned()
                    }
                    std::io::ErrorKind::TimedOut => "Служба не ответила вовремя.".to_owned(),
                    std::io::ErrorKind::PermissionDenied => {
                        "Доступ к службе запрещён. Проверьте владельца и права XDG_RUNTIME_DIR."
                            .to_owned()
                    }
                    _ => format!("Ошибка связи с veyrad ({e})."),
                }),
            )
        })
    }
    fn reload(&mut self) {
        self.draft = self.profile.clone().unwrap_or_default();
        self.dirty = false;
        self.conflict = false;
        self.error = None;
    }
    fn measure(&mut self, s: Session) {
        if s.phase == Phase::Connected {
            let now = std::time::Instant::now();
            if let Some((at, rx, tx)) = self.last_sample {
                let elapsed = now.duration_since(at).as_secs_f32();
                if elapsed >= 0.5 {
                    let scale = 8. / elapsed / 1e6;
                    self.rates.push_back([
                        s.rx.saturating_sub(rx) as f32 * scale,
                        s.tx.saturating_sub(tx) as f32 * scale,
                    ]);
                    if self.rates.len() > 60 {
                        self.rates.pop_front();
                    }
                    self.last_sample = Some((now, s.rx, s.tx));
                }
            } else {
                self.last_sample = Some((now, s.rx, s.tx));
            }
        } else {
            self.last_sample = None;
            if s.phase == Phase::Starting {
                self.rates.clear();
            }
        }
        self.session = s;
    }
    fn receive(&mut self, result: Result<Reply, String>) {
        let result = match result {
            Ok(Reply::Overview {
                profile,
                imported,
                session,
            }) => {
                self.imported = imported;
                self.measure(session);
                Ok(Reply::Snapshot(profile))
            }
            other => other,
        };
        let writing = std::mem::take(&mut self.writing);
        self.pending = false;
        self.service = Service::Online;
        match result {
            Ok(Reply::Overview { .. }) => unreachable!(),
            Err(e) => self.service = Service::Offline(e),
            Ok(Reply::Unreadable(e)) => self.service = Service::Unreadable(e),
            Ok(Reply::Rejected(e)) => self.error = Some(e),
            Ok(Reply::Conflict(profile)) => {
                self.profile = profile;
                self.conflict = true;
            }
            Ok(Reply::Snapshot(profile)) => {
                let changed = self.profile != profile;
                self.profile = profile;
                if writing || self.imported && changed {
                    self.reload();
                    self.page = Page::Home;
                } else if changed && !self.dirty && !self.conflict {
                    self.reload();
                } else if changed {
                    self.conflict = true;
                }
            }
        }
    }
    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Tray(false) if !self.tray => {}
            Msg::Show | Msg::Tray(false) => {
                if matches!(msg, Msg::Tray(false)) {
                    self.tray = false;
                }
                return window::oldest().and_then(|id| {
                    Task::batch([
                        window::set_mode(id, window::Mode::Windowed),
                        window::gain_focus(id),
                    ])
                });
            }
            Msg::Tray(true) => self.tray = true,
            Msg::Close(id) if self.tray => return window::set_mode(id, window::Mode::Hidden),
            Msg::Close(_) | Msg::Exit => return iced::exit(),
            Msg::Choose if !self.writing => {
                return Task::perform(
                    async {
                        let result = tokio::process::Command::new("zenity")
                            .args([
                                "--file-selection",
                                "--title=Профиль AmneziaWG",
                                "--file-filter=*.conf",
                            ])
                            .output()
                            .await
                            .map_err(|_| "Для выбора файла установите zenity.".to_string())?;
                        if !result.status.success() {
                            return Ok(None);
                        }
                        Ok(Some(std::path::PathBuf::from(
                            String::from_utf8(result.stdout)
                                .map_err(|_| "Неверное имя файла.".to_string())?
                                .trim_end(),
                        )))
                    },
                    Msg::Chosen,
                );
            }
            Msg::Chosen(Err(e)) => self.error = Some(e),
            Msg::Chosen(Ok(Some(path))) if !self.writing => {
                return self.request(Request::Import(path), false);
            }
            Msg::Connect if !self.writing => return self.request(Request::Connect, false),
            Msg::Reset if !self.writing => return self.request(Request::Reset, false),
            Msg::Disconnect if !self.writing => return self.request(Request::Disconnect, false),
            Msg::Refresh(launch) if !self.pending => {
                return self.request(Request::Overview, launch);
            }
            Msg::Received(id, result) if id == self.generation => self.receive(result),
            Msg::Reload => self.reload(),
            Msg::Go(page) => self.page = page,
            Msg::Address(s) if !self.writing => {
                self.draft.endpoint = s;
                self.dirty = true;
                self.error = None
            }
            Msg::Location(s) if !self.writing => {
                self.draft.location = s;
                self.dirty = true;
                self.error = None
            }
            Msg::Save | Msg::Clear
                if !self.writing && !self.conflict && self.service == Service::Online =>
            {
                let next = if matches!(msg, Msg::Save) {
                    match self.draft.validate() {
                        Ok(p) => Some(p),
                        Err(e) => {
                            self.error = Some(e.into());
                            return Task::none();
                        }
                    }
                } else {
                    None
                };
                return self.request(
                    Request::Replace {
                        expected: self.profile.clone(),
                        next,
                    },
                    false,
                );
            }
            Msg::Key(k) => {
                use keyboard::key::Named::*;
                let i = self.page as usize;
                match k {
                    Tab | ArrowRight => self.page = PAGES[(i + 1) % 3],
                    ArrowLeft => self.page = PAGES[(i + 2) % 3],
                    Enter | Space
                        if self.page == Page::Home
                            && self.session.locked
                            && self.session.phase == Phase::Failed =>
                    {
                        return self.update(Msg::Reset);
                    }
                    Enter | Space
                        if self.page == Page::Home
                            && self.imported
                            && self.service == Service::Online =>
                    {
                        return self.update(if self.session.phase.active() {
                            Msg::Disconnect
                        } else {
                            Msg::Connect
                        });
                    }
                    Enter | Space if self.page == Page::Home && self.service == Service::Online => {
                        return self.update(Msg::Choose);
                    }
                    Escape => self.page = Page::Home,
                    _ => {}
                }
            }
            _ => {}
        }
        Task::none()
    }
    fn subscription(&self) -> Subscription<Msg> {
        let keys = keyboard::listen().map(|event| match event {
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(k),
                repeat: false,
                ..
            } => Msg::Key(k),
            _ => Msg::Ignore,
        });
        Subscription::batch([
            keys,
            Subscription::run(tray::events),
            window::close_requests().map(Msg::Close),
            iced::time::every(Duration::from_secs(1)).map(|_| Msg::Refresh(false)),
        ])
    }
    fn view(&self) -> Element<'_, Msg> {
        responsive(move |size| self.layout(size.width)).into()
    }
}
pub fn run() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title("Veyra VPN")
        .window(iced::window::Settings {
            size: Size::new(1080., 710.),
            min_size: Some(Size::new(340., 440.)),
            ..Default::default()
        })
        .exit_on_close_request(false)
        .centered()
        .font(&include_bytes!("../../../assets/fonts/Lato-Regular.ttf")[..])
        .font(&include_bytes!("../../../assets/fonts/Lato-Bold.ttf")[..])
        .default_font(Font::with_name("Lato"))
        .theme(|_: &App| Theme::Dark)
        .subscription(App::subscription)
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn profile(value: &str) -> Profile {
        Profile {
            endpoint: value.into(),
            location: String::new(),
        }
    }
    #[test]
    fn rates_reset_between_sessions() {
        let mut app = App::default();
        let connected = Session {
            phase: Phase::Connected,
            rx: 1_000_000,
            tx: 500_000,
            ..Default::default()
        };
        app.last_sample = Some((std::time::Instant::now() - Duration::from_secs(1), 0, 0));
        app.measure(connected);
        let [rx, tx] = app.rates[0];
        assert!(rx > 7.5 && rx <= 8.0 && tx == rx / 2.);
        app.measure(Session {
            phase: Phase::Starting,
            ..Default::default()
        });
        assert!(app.rates.is_empty() && app.last_sample.is_none());
    }
    #[test]
    fn reconnect_preserves_unsaved_input() {
        let mut app = App::default();
        app.receive(Ok(Reply::Snapshot(Some(profile("one.example")))));
        let _task = app.update(Msg::Address("draft.example".into()));
        app.receive(Err("offline".into()));
        app.receive(Ok(Reply::Snapshot(Some(profile("two.example")))));
        assert!(app.conflict);
        assert_eq!(app.draft.endpoint, "draft.example");
        app.reload();
        assert_eq!(app.draft.endpoint, "two.example");
    }
    #[test]
    fn stale_snapshot_cannot_undo_save() {
        let mut app = App {
            generation: 2,
            writing: true,
            ..Default::default()
        };
        let _task = app.update(Msg::Received(
            2,
            Ok(Reply::Snapshot(Some(profile("new.example")))),
        ));
        let _task = app.update(Msg::Received(1, Ok(Reply::Snapshot(None))));
        assert_eq!(app.draft.endpoint, "new.example");
    }
}
