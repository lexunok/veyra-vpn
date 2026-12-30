use super::column;
use super::*;
fn label(s: impl Into<String>, size: u32, c: Color) -> View {
    text(s.into()).size(size).color(c).into()
}
fn bold(s: impl Into<String>, size: u32, c: Color) -> View {
    text(s.into()).size(size).color(c).font(BOLD).into()
}
fn panel(c: Color, r: f32) -> container::Style {
    container::Style::default()
        .background(c)
        .border(iced::border::rounded(r))
}
fn card(content: impl Into<View>) -> View {
    container(content.into())
        .padding(20)
        .width(Fill)
        .style(|_| panel(PANEL, 18.))
        .into()
}
fn brand() -> View {
    row![
        canvas(Art::Logo).width(34).height(34),
        bold("Veyra VPN", 23, FG)
    ]
    .align_y(Center)
    .spacing(10)
    .into()
}
fn badge(service: &Service, phase: Phase) -> View {
    let (status, color) = match service {
        Service::Starting => ("Запуск", MUTED),
        Service::Online => match phase {
            Phase::Connected => ("Подключено", MINT),
            Phase::Retrying => ("Повтор", BLUE),
            Phase::Starting => ("Запуск", BLUE),
            Phase::Stopping => ("Остановка", MUTED),
            Phase::Off => ("Отключено", MUTED),
            Phase::Failed => ("Ошибка", RED),
        },
        Service::Offline(_) => ("Нет связи", RED),
        Service::Unreadable(_) => ("Ошибка", RED),
    };
    container(bold(status, 13, color))
        .padding([6, 11])
        .style(|_| panel(PANEL, 8.))
        .into()
}
fn metric(k: &str, v: impl Into<String>) -> View {
    row![label(k, 15, MUTED), space().width(Fill), bold(v, 15, FG)]
        .align_y(Center)
        .spacing(8)
        .into()
}
impl App {
    fn nav(&self, page: Page, wide: bool) -> View {
        let selected = self.page == page;
        let icon = canvas(Art::Nav(page)).width(20).height(20);
        let title = bold(
            page.title(),
            if wide { 16 } else { 13 },
            if selected { MINT } else { MUTED },
        );
        let body: View = if wide {
            row![icon, title].align_y(Center).spacing(12).into()
        } else {
            container(column![icon, title].spacing(5).align_x(Center))
                .center_x(Fill)
                .into()
        };
        button(body)
            .width(Fill)
            .padding(if wide { 14 } else { 8 })
            .style(move |_, s| {
                let bg = if selected {
                    color!(0x193933)
                } else if s == button::Status::Hovered {
                    LINE
                } else {
                    Color::TRANSPARENT
                };
                button::Style {
                    background: Some(bg.into()),
                    border: iced::border::rounded(12),
                    ..Default::default()
                }
            })
            .on_press(Msg::Go(page))
            .into()
    }
    pub(super) fn layout(&self, width: f32) -> View {
        let wide = width >= 900.;
        let pad = if wide { 32 } else { 14 };
        let header: View = if wide {
            row![
                bold(self.page.title(), 29, FG),
                space().width(Fill),
                badge(&self.service, self.session.phase)
            ]
            .align_y(Center)
            .into()
        } else {
            row![
                brand(),
                space().width(Fill),
                badge(&self.service, self.session.phase)
            ]
            .align_y(Center)
            .into()
        };
        let page = match self.page {
            Page::Home => self.home(wide),
            Page::Stats => self.stats(),
            Page::Settings => self.settings(),
        };
        let page: View = match &self.service {
            Service::Online => page,
            Service::Starting => card(label("Получаем состояние службы…", 16, MUTED)),
            state => {
                let (title, details) = match state {
                    Service::Offline(e) => ("Нет связи со службой", e),
                    Service::Unreadable(e) => ("Ошибка профиля", e),
                    _ => unreachable!(),
                };
                card(
                    column![
                        bold(title, 20, RED),
                        label(details, 15, MUTED),
                        label(
                            "Состояние проверяется каждую секунду. Черновик останется в окне.",
                            15,
                            FG
                        ),
                        primary("Повторить", Msg::Refresh(true))
                    ]
                    .spacing(16),
                )
            }
        };
        let body = container(
            column![
                header,
                scrollable(page)
                    .direction(scrollable::Direction::Vertical(
                        scrollable::Scrollbar::default().width(3).scroller_width(3)
                    ))
                    .spacing(5)
                    .height(Fill)
            ]
            .spacing(if wide { 26 } else { 14 }),
        )
        .padding(pad)
        .width(Fill)
        .height(Fill);
        let nav = |p| self.nav(p, wide);
        let layout: View = if wide {
            let sidebar = column![
                container(brand()).padding([10, 12]),
                space().height(22),
                nav(Page::Home),
                nav(Page::Stats),
                nav(Page::Settings),
                space().height(Fill),
                container(
                    column![label(
                        concat!("Veyra VPN   /   ", env!("CARGO_PKG_VERSION")),
                        14,
                        MUTED
                    )]
                    .spacing(5)
                )
                .padding(12)
            ]
            .spacing(6);
            row![
                container(sidebar)
                    .padding(18)
                    .width(220)
                    .height(Fill)
                    .style(|_| panel(color!(0x161b1f), 0.)),
                body
            ]
            .into()
        } else {
            column![
                body,
                container(row![nav(Page::Home), nav(Page::Stats), nav(Page::Settings)].spacing(3))
                    .padding(6)
                    .style(|_| panel(PANEL, 0.))
            ]
            .into()
        };
        container(layout)
            .width(Fill)
            .height(Fill)
            .style(|_| panel(BG, 0.))
            .into()
    }

    fn home(&self, wide: bool) -> View {
        let session = &self.session;
        let (title, caption, action, msg) = match session.phase {
            Phase::Connected => (
                "VPN подключён",
                "Весь трафик IPv4 через AmneziaWG",
                "Отключить",
                Msg::Disconnect,
            ),
            Phase::Starting => (
                "Подключение…",
                "Ожидаем разрешение и ответ сервера",
                "Отменить",
                Msg::Disconnect,
            ),
            Phase::Retrying => (
                "Восстановление…",
                "Повторяем подключение",
                "Отключить",
                Msg::Disconnect,
            ),
            Phase::Stopping => (
                "Отключение…",
                "Восстанавливаем сеть",
                "Подождите",
                Msg::Disconnect,
            ),
            Phase::Failed if session.locked => (
                "Сеть заблокирована",
                "Kill Switch остался включён",
                "Восстановить сеть",
                Msg::Reset,
            ),
            _ if self.imported => (
                "VPN отключён",
                "Профиль AmneziaWG",
                "Подключить",
                Msg::Connect,
            ),
            _ => (
                "Добавьте профиль",
                "Выберите файл AmneziaWG (.conf)",
                "Импортировать",
                Msg::Choose,
            ),
        };
        let hero = stack![
            canvas(Art::Scene)
                .width(Fill)
                .height(if wide { 230 } else { 194 }),
            container(
                column![
                    bold(title, if wide { 32 } else { 22 }, FG),
                    label(caption, 16, FG),
                    space().height(if wide { 16 } else { 4 }),
                    primary(action, msg)
                ]
                .spacing(12)
            )
            .padding(if wide { 32 } else { 18 })
        ];
        let profile = self.profile.as_ref();
        let location = profile
            .map(|p| p.location.as_str())
            .filter(|v| !v.is_empty())
            .unwrap_or("Не указана");
        let address = profile.map(|p| p.endpoint.as_str()).unwrap_or("Не задан");
        let server = card(
            column![
                bold("Сервер", 19, FG),
                label("Адрес", 14, MUTED),
                text(address.to_owned())
                    .color(FG)
                    .wrapping(text::Wrapping::Glyph),
                label("Локация", 14, MUTED),
                text(location.to_owned())
                    .color(FG)
                    .wrapping(text::Wrapping::Glyph),
                metric(
                    "Kill Switch",
                    if session.locked {
                        "Включён"
                    } else {
                        "—"
                    }
                ),
                metric("Повторные попытки", session.retries.to_string())
            ]
            .spacing(13),
        );
        let chart = self.traffic(92);
        let details: View = if wide {
            row![server, chart].spacing(18).into()
        } else {
            column![server, chart].spacing(14).into()
        };
        let hint = if session.locked && session.phase == Phase::Failed {
            "Восстановление вернёт прямой доступ в интернет без VPN."
        } else if session.locked {
            "Прямой выход и IPv6 заблокированы. Для возврата обычной сети отключите VPN."
        } else {
            "Закрытие окна не отключает VPN. Для остановки используйте кнопку «Отключить»."
        };
        let mut content = column![hero].spacing(18);
        if let Some(e) = &self.error {
            content = content.push(label(e, 15, RED));
        }
        if !session.message.is_empty() {
            content = content.push(label(&session.message, 15, RED));
        }
        content.push(details).push(label(hint, 14, MUTED)).into()
    }
    fn traffic(&self, height: u32) -> View {
        let rate = |i: usize| match self.rates.back() {
            Some(r) if self.session.phase == Phase::Connected => format!("{:.2}", r[i]),
            _ => "—".into(),
        };
        card(
            column![
                bold("Скорость, Мбит/с", 19, FG),
                row![
                    bold(format!("Приём   {}", rate(0)), 15, MINT),
                    space().width(Fill),
                    bold(format!("Передача   {}", rate(1)), 15, BLUE)
                ],
                canvas(Art::Chart(self.rates.iter().copied().collect()))
                    .width(Fill)
                    .height(height),
                label(
                    if self.rates.is_empty() {
                        "Нет данных о трафике"
                    } else {
                        "Последние 60 замеров"
                    },
                    14,
                    MUTED
                )
            ]
            .spacing(18),
        )
    }
    fn stats(&self) -> View {
        let t = self.session.seconds;
        let amount = |n: u64| format!("{:.2} МиБ", n as f64 / 1048576.);
        column![
            self.traffic(175),
            card(
                column![
                    bold("Сеанс", 19, FG),
                    metric(
                        "Время в сети",
                        format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
                    ),
                    metric("Принято", amount(self.session.rx)),
                    metric("Отправлено", amount(self.session.tx))
                ]
                .spacing(16)
            )
        ]
        .spacing(18)
        .into()
    }
    fn settings(&self) -> View {
        let mut awg = column![bold("AmneziaWG", 20, FG)].spacing(14);
        if self.session.phase.active() {
            return card(
                awg.push(label("Перед сменой профиля отключите VPN.", 16, MUTED))
                    .push(primary("К подключению", Msg::Go(Page::Home))),
            );
        }
        if self.imported {
            if let Some(p) = &self.profile {
                awg = awg.push(label(&p.endpoint, 16, FG));
            }
            if let Some(e) = &self.error {
                awg = awg.push(label(e, 15, RED));
            }
            return card(
                awg.push(primary("Заменить профиль", Msg::Choose)).push(
                    button(bold("Удалить профиль", 15, RED))
                        .style(button::text)
                        .on_press(Msg::Clear),
                ),
            );
        }
        let mut form = column![
            bold("Заметка о сервере", 20, FG),
            label(
                "Укажите только адрес. Не вводите ключи или пароли.",
                15,
                MUTED
            )
        ]
        .spacing(15);
        if !self.writing {
            form = form
                .push(bold("Адрес сервера", 15, FG))
                .push(
                    text_input("IP или домен, порт необязателен", &self.draft.endpoint)
                        .padding(12)
                        .on_input(Msg::Address)
                        .on_submit(Msg::Save),
                )
                .push(bold("Локация · необязательно", 15, FG))
                .push(
                    text_input("Страна, регион или город", &self.draft.location)
                        .padding(12)
                        .on_input(Msg::Location)
                        .on_submit(Msg::Save),
                );
        }
        if let Some(e) = &self.error {
            form = form.push(label(e, 15, RED));
        }
        if self.writing {
            form = form.push(label("Сохраняем изменения…", 15, MUTED));
        } else if self.conflict {
            form = form
                .push(label(
                    "Профиль изменился. При загрузке новой версии текущий черновик будет заменён.",
                    15,
                    RED,
                ))
                .push(primary("Загрузить из службы", Msg::Reload));
        } else {
            form = form.push(primary("Сохранить", Msg::Save));
            if self.profile.is_some() {
                form = form.push(
                    button(bold("Удалить адрес", 15, RED))
                        .style(button::text)
                        .on_press(Msg::Clear),
                );
            }
        }
        column![card(awg.push(primary("Импортировать .conf",Msg::Choose))),card(form),card(column![bold("О подключении",18,FG),label("Адрес хранится на этом устройстве. Локация служит подписью и не подтверждает страну выхода.",15,MUTED)].spacing(12))].spacing(18).into()
    }
}
fn primary(name: &str, msg: Msg) -> View {
    button(bold(name, 16, BG))
        .padding([13, 22])
        .style(|_, s| button::Style {
            background: Some(
                if s == button::Status::Hovered {
                    color!(0x87f8d7)
                } else {
                    MINT
                }
                .into(),
            ),
            border: iced::border::rounded(25),
            ..Default::default()
        })
        .on_press(msg)
        .into()
}
