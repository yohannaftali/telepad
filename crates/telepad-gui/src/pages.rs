//! Every page of the workspace: its title and icon, what closing it means,
//! its first size. The pages themselves are added step by step (#273).

use telepad_app::workspace::{Win, WsMsg};
use telepad_app::{Model, Msg};
use telepad_core::config::SetKind;

use crate::icons;

/// Icon and title of a page.
pub fn title(m: &Model, w: Win) -> (&'static str, String) {
    let alias = |id: u64| {
        m.files
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.host.alias.to_string())
            .unwrap_or_default()
    };
    match w {
        Win::MyComputer => (icons::DESKTOP, "My Computer".into()),
        Win::Overview => (icons::OVERVIEW, "Hosts".into()),
        Win::Docker => (icons::CONTAINER, "Docker / Podman".into()),
        Win::Kube => (icons::NETWORK, "Kubernetes".into()),
        Win::Swarm => (icons::STACK, "Docker Swarm".into()),
        Win::Host => (
            icons::DESKTOP,
            m.selected
                .and_then(|i| m.hosts.get(i))
                .map_or("Host".into(), |h| format!("Host — {}", h.entry.alias)),
        ),
        Win::HostSync => (icons::SYNC, "Host Management".into()),
        Win::Keys => (icons::KEY, "Authorized keys".into()),
        Win::Strategy => (icons::CLOCK, "Update Strategy".into()),
        Win::Files(id) => (icons::FOLDER, format!("Files — {}", alias(id))),
        Win::Db(id) => (
            icons::DATABASE,
            m.db.iter()
                .find(|s| s.id == id)
                .map_or("Database".into(), |s| s.target.title()),
        ),
        Win::Editor(id) => (icons::CODE, format!("Editor — {}", alias(id))),
        Win::Logins(id) => (
            icons::ROWS,
            m.logins
                .iter()
                .find(|s| s.id == id)
                .map_or("Log info".into(), |s| format!("Log info — {}", s.alias)),
        ),
        Win::Sets(SetKind::Group) => (icons::FOLDERS, "Groups".into()),
        Win::Sets(SetKind::Cluster) => (icons::CIRCLES_THREE, "Clusters".into()),
        Win::SetHosts(id) => {
            let p = m.set_pages.iter().find(|p| p.id == id);
            let glyph = match p.map(|p| p.kind) {
                Some(SetKind::Cluster) => icons::CIRCLES_THREE,
                _ => icons::FOLDERS,
            };
            (glyph, p.map_or("Hosts".into(), |p| p.title()))
        }
        Win::Portainers => (icons::PORTAINER, "Portainers".into()),
        Win::Config => (icons::GEAR, "Config".into()),
        Win::Security => (icons::SHIELD, "Security".into()),
        Win::Certificates => (icons::CERTIFICATE, "Certificates".into()),
        Win::Portainer(id) => (
            icons::PORTAINER,
            m.pt_pages
                .iter()
                .find(|p| p.id == id)
                .map_or("Portainer".into(), |p| p.title()),
        ),
        Win::PtStack(id) => (
            icons::STACK,
            m.pt_editors
                .iter()
                .find(|e| e.id == id)
                .map_or("Stack".into(), |e| e.title()),
        ),
        Win::PtVars(id) => (
            icons::ROWS,
            m.pt_editors
                .iter()
                .find(|e| e.id == id)
                .map_or("Variables".into(), |e| e.vars_title()),
        ),
    }
}

/// What closing a page means: some just close, the others end their session
/// (which may ask first, e.g. unsaved editor tabs).
pub fn close_msg(w: Win) -> Msg {
    use telepad_app::files::FmMsg;
    use telepad_app::portainer::PtMsg;
    match w {
        Win::MyComputer
        | Win::Overview
        | Win::Docker
        | Win::Kube
        | Win::Swarm
        | Win::Strategy
        | Win::Sets(_)
        | Win::Portainers
        | Win::Config
        | Win::Security
        | Win::Certificates => Msg::Ws(WsMsg::Close(w)),
        Win::Portainer(id) => Msg::Portainer(PtMsg::ClosePage(id)),
        Win::PtStack(id) => Msg::Portainer(PtMsg::EditorClose(id)),
        Win::PtVars(id) => Msg::Portainer(PtMsg::CloseVars(id)),
        Win::SetHosts(id) => Msg::Sets(telepad_app::sets::StMsg::ClosePage(id)),
        Win::Host => Msg::Select(None),
        Win::HostSync => Msg::HostSync(telepad_app::hostsync::HsMsg::Close),
        Win::Keys => Msg::KeysClose,
        Win::Files(id) => Msg::Files(FmMsg::Close(id)),
        Win::Db(id) => Msg::Db(telepad_app::db::DbMsg::Close(id)),
        Win::Logins(id) => Msg::Logins(telepad_app::logins::LgMsg::Close(id)),
        Win::Editor(id) => Msg::Files(FmMsg::Editor {
            id,
            msg: telepad_app::editor::EdMsg::CloseWindow,
        }),
    }
}

/// First size of a page's window (made smaller when the workspace is).
pub fn default_size(w: Win) -> [f32; 2] {
    match w {
        Win::MyComputer | Win::Host => [900.0, 640.0],
        Win::Overview | Win::Docker | Win::Kube | Win::Swarm | Win::SetHosts(_) => [1000.0, 600.0],
        Win::HostSync | Win::Security => [1150.0, 680.0],
        Win::Keys => [660.0, 560.0],
        Win::Strategy => [960.0, 470.0],
        Win::Files(_) => [1200.0, 720.0],
        Win::Db(_) => [1150.0, 700.0],
        Win::Editor(_) | Win::PtStack(_) => [1050.0, 720.0],
        Win::Logins(_) | Win::Certificates => [1200.0, 640.0],
        Win::Sets(_) => [820.0, 520.0],
        Win::Portainers => [1000.0, 480.0],
        Win::Config => [1100.0, 680.0],
        Win::Portainer(_) => [1100.0, 700.0],
        Win::PtVars(_) => [760.0, 520.0],
    }
}
