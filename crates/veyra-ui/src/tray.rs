use super::Msg;
use iced::futures::{SinkExt, Stream};
use ksni::TrayMethods;
use tokio::sync::mpsc;

struct Tray(mpsc::UnboundedSender<Msg>);
impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "veyra".into()
    }
    fn title(&self) -> String {
        "Veyra VPN".into()
    }
    fn icon_name(&self) -> String {
        "network-vpn".into()
    }
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.0.send(Msg::Show);
    }
    fn watcher_online(&self) {
        let _ = self.0.send(Msg::Tray(true));
    }
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        let _ = self.0.send(Msg::Tray(false));
        true
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        [
            ("Открыть Veyra", Msg::Show),
            ("Отключить VPN", Msg::Disconnect),
            ("Закрыть окно", Msg::Exit),
        ]
        .into_iter()
        .map(|(label, message)| {
            ksni::menu::StandardItem {
                label: label.into(),
                activate: Box::new(move |t: &mut Self| {
                    let _ = t.0.send(message.clone());
                }),
                ..Default::default()
            }
            .into()
        })
        .collect()
    }
}
pub fn events() -> impl Stream<Item = Msg> {
    iced::stream::channel(
        8,
        |mut out: iced::futures::channel::mpsc::Sender<Msg>| async move {
            let (tx, mut rx) = mpsc::unbounded_channel();
            if let Ok(_handle) = Tray(tx).spawn().await {
                let _ = out.send(Msg::Tray(true)).await;
                while let Some(event) = rx.recv().await {
                    if out.send(event).await.is_err() {
                        break;
                    }
                }
            }
            let _ = out.send(Msg::Tray(false)).await;
            std::future::pending::<()>().await;
        },
    )
}
