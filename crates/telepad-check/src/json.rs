//! What `telepad-check --json` prints (#302): its own types, one per object,
//! filled from the domain. A field added to or renamed in the domain does not
//! change the output by itself: the conversion stops compiling until the new
//! field is either added here or left out on purpose.
//!
//! The output is an interface other programs read. Add fields; do not rename
//! or remove them. `tests/fixtures/report.json` holds a full example.

use serde::Serialize;
use telepad_core::{cluster, features, gpu, model, portainer, security};

/// From a domain value to what is printed.
trait Print<T> {
    fn print(self) -> T;
}

macro_rules! as_is {
    ($($t:ty),* $(,)?) => { $(impl Print<$t> for $t {
        fn print(self) -> $t { self }
    })* };
}

as_is!(
    String,
    bool,
    u16,
    u32,
    u64,
    i64,
    f32,
    [f32; 3],
    (String, String),
    (String, u32),
    (Option<u32>, u32, u32),
);

impl<A: Print<B>, B> Print<Option<B>> for Option<A> {
    fn print(self) -> Option<B> {
        self.map(Print::print)
    }
}

impl<A: Print<B>, B> Print<Vec<B>> for Vec<A> {
    fn print(self) -> Vec<B> {
        self.into_iter().map(Print::print).collect()
    }
}

macro_rules! dto {
    ($name:ident from $from:path { $($field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Debug, Serialize)]
        pub struct $name { $($field: $ty),* }

        impl From<$from> for $name {
            fn from(v: $from) -> Self {
                // Every field by name: a new one in the domain must be decided on.
                let $from { $($field),* } = v;
                Self { $($field: $field.print()),* }
            }
        }

        impl Print<$name> for $from {
            fn print(self) -> $name { self.into() }
        }
    };
}

impl Print<String> for model::BmcError {
    fn print(self) -> String {
        self.to_string()
    }
}

impl Print<&'static str> for model::SensorKind {
    fn print(self) -> &'static str {
        match self {
            model::SensorKind::Temperature => "Temperature",
            model::SensorKind::Fan => "Fan",
            model::SensorKind::FanPercent => "FanPercent",
            model::SensorKind::Power => "Power",
        }
    }
}

impl Print<&'static str> for cluster::WorkloadKind {
    fn print(self) -> &'static str {
        match self {
            cluster::WorkloadKind::Deployment => "Deployment",
            cluster::WorkloadKind::StatefulSet => "StatefulSet",
            cluster::WorkloadKind::DaemonSet => "DaemonSet",
        }
    }
}

dto!(HostReport from model::HostReport {
    hostname: String,
    os_name: String,
    os_pretty: String,
    os_id: String,
    os_version_id: String,
    maintenance: Maintenance,
    cluster: Cluster,
    kernel: String,
    os_type: String,
    arch: String,
    uptime_secs: Option<u64>,
    load_avg: Option<[f32; 3]>,
    cpu_model: String,
    cpu_cores: Option<u32>,
    cpu_core_kinds: Vec<CoreKind>,
    cpu_usage_pct: Option<f32>,
    memory: Option<Memory>,
    disks: Vec<Disk>,
    addresses: Vec<NetAddr>,
    sensors: Vec<Sensor>,
    sensors_note: Option<String>,
    has_bmc: bool,
    bmc_error: Option<String>,
    docker: Docker,
    listeners: Vec<Listener>,
    rdp_only: bool,
    ping_ms: Option<f32>,
    rdp_open: bool,
    security: Option<WindowsSecurity>,
    apps: Option<Vec<App>>,
    features: Option<Vec<Feature>>,
    features_error: Option<String>,
    gpus: Vec<Gpu>,
    gpu_live: Vec<Gpu>,
    sec_live: Option<LiveSec>,
    sec_slow: Option<SlowSec>,
});

dto!(CoreKind from model::CoreKind {
    name: String,
    count: u32,
});

dto!(Maintenance from model::Maintenance {
    today: Option<String>,
    reboot_required: Option<bool>,
    reboot_packages: Vec<String>,
    updates: Option<u32>,
    security_updates: Option<u32>,
    last_update: Option<String>,
    end_of_support: Option<String>,
});

dto!(Memory from model::Memory {
    total_kb: u64,
    available_kb: u64,
    swap_total_kb: u64,
    swap_free_kb: u64,
});

dto!(Disk from model::Disk {
    filesystem: String,
    mount: String,
    total_kb: u64,
    used_kb: u64,
    available_kb: u64,
});

dto!(NetAddr from model::NetAddr {
    interface: String,
    family: String,
    address: String,
});

dto!(Sensor from model::Sensor {
    kind: &'static str,
    chip: String,
    label: String,
    value: f32,
});

dto!(Docker from model::Docker {
    unavailable: Option<String>,
    runtime: String,
    containers: Vec<Container>,
});

dto!(Container from model::Container {
    id: String,
    name: String,
    image: String,
    state: String,
    status: String,
    ports: String,
    stack: String,
    working_dir: String,
    config_files: String,
    mounts_socket: bool,
    published: Vec<PortMap>,
    networks: Vec<(String, String)>,
});

dto!(PortMap from model::PortMap {
    host_ip: String,
    host_port: u16,
    container_port: u16,
    proto: String,
});

dto!(Listener from model::Listener {
    proto: String,
    address: String,
    port: u16,
    process: String,
});

dto!(WindowsSecurity from model::Security {
    antivirus: Vec<Antivirus>,
    firewall_profiles: Vec<FirewallProfile>,
    firewall_products: Vec<String>,
    app_control: Option<bool>,
});

dto!(Antivirus from model::Antivirus {
    name: String,
    on: bool,
    up_to_date: Option<bool>,
    version: Option<String>,
    updated: Option<String>,
    age_days: Option<u32>,
});

dto!(FirewallProfile from model::FirewallProfile {
    name: String,
    on: bool,
});

#[derive(Debug, Serialize)]
pub struct App {
    name: String,
    version: String,
    publisher: String,
    installed: Option<String>,
    size_kb: Option<u64>,
}

impl Print<App> for model::App {
    fn print(self) -> App {
        // How it is removed (#332) is only for the window.
        let model::App {
            name,
            version,
            publisher,
            installed,
            size_kb,
            key: _,
            blocked: _,
        } = self;
        App {
            name,
            version,
            publisher,
            installed,
            size_kb,
        }
    }
}

dto!(Feature from features::Feature {
    name: String,
    title: String,
    state: &'static str,
});

impl Print<String> for features::FeatureName {
    fn print(self) -> String {
        self.as_str().to_string()
    }
}

impl Print<&'static str> for features::FeatureState {
    fn print(self) -> &'static str {
        match self {
            features::FeatureState::On => "on",
            features::FeatureState::Off => "off",
            features::FeatureState::Removed => "removed",
            features::FeatureState::Unknown => "unknown",
        }
    }
}

dto!(Gpu from gpu::Gpu {
    name: String,
    pci: String,
    vendor: String,
    driver: String,
    vram_bytes: Option<u64>,
    shared: bool,
    vram_used_bytes: Option<u64>,
    load_pct: Option<f32>,
    power_w: Option<f32>,
    power_limit_w: Option<f32>,
});

dto!(Cluster from cluster::Cluster {
    swarm: Option<Swarm>,
    kube: Option<Kube>,
    kube_error: Option<String>,
});

dto!(Swarm from cluster::Swarm {
    manager: bool,
    cluster_id: String,
    node_id: String,
    nodes: Vec<SwarmNode>,
    stacks: Vec<(String, u32)>,
    services: Vec<SwarmService>,
    failing_tasks: Vec<SwarmTask>,
});

dto!(SwarmNode from cluster::SwarmNode {
    id: String,
    hostname: String,
    status: String,
    availability: String,
    manager_status: String,
    engine: String,
    is_self: bool,
});

dto!(SwarmService from cluster::SwarmService {
    id: String,
    name: String,
    stack: String,
    mode: String,
    image: String,
    ports: String,
    running: u32,
    desired: u32,
});

dto!(SwarmTask from cluster::SwarmTask {
    name: String,
    node: String,
    state: String,
    error: String,
});

dto!(Kube from cluster::Kube {
    tool: String,
    cluster_id: String,
    nodes: Vec<KubeNode>,
    workloads: Vec<Workload>,
    pods_total: u32,
    problem_pods: Vec<Pod>,
});

dto!(KubeNode from cluster::KubeNode {
    name: String,
    ready: bool,
    version: String,
});

dto!(Workload from cluster::Workload {
    kind: &'static str,
    namespace: String,
    name: String,
    ready: u32,
    desired: u32,
});

dto!(Pod from cluster::Pod {
    namespace: String,
    name: String,
    phase: String,
    restarts: u32,
    reason: String,
});

dto!(LiveSec from security::LiveSec {
    meta: Meta,
    procs: Vec<Proc>,
    conns: Vec<Conn>,
    mailq: Option<MailQueue>,
    noaccess: Vec<String>,
});

dto!(SlowSec from security::SlowSec {
    meta: Meta,
    startup: Vec<StartupEntry>,
    keys: Vec<AccountKey>,
    mounts: Vec<(String, String)>,
    sudo: Vec<(String, String)>,
    writable: Vec<(String, String)>,
    firewall: Vec<Firewall>,
    audits: Vec<Audit>,
    apps: Vec<SecApp>,
    noaccess: Vec<String>,
});

dto!(Meta from security::Meta {
    version: u32,
    mode: String,
    uid: Option<u32>,
    user: String,
    now: Option<i64>,
    via: String,
    sha: String,
    self_stat: String,
    sudoers_stat: String,
    sudoers_lines: Vec<String>,
    helper: String,
});

dto!(Proc from security::Proc {
    pid: u32,
    user: String,
    cpu: Option<f32>,
    why: String,
    exe: String,
    args: String,
});

dto!(Conn from security::Conn {
    outbound: bool,
    local: String,
    remote_ip: String,
    remote_port: u16,
    process: String,
    pid: Option<u32>,
});

dto!(MailQueue from security::MailQueue {
    tool: String,
    count: u32,
    senders: Vec<(String, u32)>,
});

dto!(AccountKey from security::AccountKey {
    user: String,
    shell: String,
    path: String,
    kind: String,
    fingerprint: String,
    comment: String,
    options: String,
});

dto!(Firewall from security::Firewall {
    kind: String,
    running: String,
    saved: String,
    file: String,
});

dto!(Audit from security::Audit {
    path: String,
    name: String,
    status: String,
    time: Option<i64>,
    lines: Vec<String>,
    lynis: Option<(Option<u32>, u32, u32)>,
});

dto!(SecApp from security::App {
    profile: String,
    version: String,
    detail: String,
});

dto!(StartupEntry from security::baseline::Entry {
    kind: String,
    path: String,
    line: String,
    meta: String,
    sha: String,
});

dto!(HuntHit from security::ioc::HuntHit {
    kind: String,
    value: String,
    place: String,
    evidence: String,
});

dto!(Snapshot from portainer::Snapshot {
    version: String,
    environments: Vec<Environment>,
    stacks: Vec<Stack>,
});

dto!(Environment from portainer::Environment {
    id: i64,
    name: String,
    kind: i64,
    url: String,
    up: Option<bool>,
    stacks: Option<u64>,
    running: Option<u64>,
    total: Option<u64>,
});

dto!(Stack from portainer::Stack {
    id: i64,
    name: String,
    kind: i64,
    env: i64,
    active: Option<bool>,
    deploying: bool,
    failed: bool,
    created: Option<i64>,
    updated: Option<i64>,
    created_by: String,
    updated_by: String,
});

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/report.json");

    fn full_report() -> model::HostReport {
        model::HostReport {
            hostname: "hostname 2".into(),
            os_name: "os_name 3".into(),
            os_pretty: "os_pretty 4".into(),
            os_id: "os_id 5".into(),
            os_version_id: "os_version_id 6".into(),
            maintenance: model::Maintenance {
                today: Some("today 9".into()),
                reboot_required: Some(true),
                reboot_packages: vec!["reboot_packages 13".into()],
                updates: Some(7015),
                security_updates: Some(7017),
                last_update: Some("last_update 19".into()),
                end_of_support: Some("end_of_support 21".into()),
            },
            cluster: cluster::Cluster {
                swarm: Some(cluster::Swarm {
                    manager: true,
                    cluster_id: "cluster_id 26".into(),
                    node_id: "node_id 27".into(),
                    nodes: vec![cluster::SwarmNode {
                        id: "id 30".into(),
                        hostname: "hostname 31".into(),
                        status: "status 32".into(),
                        availability: "availability 33".into(),
                        manager_status: "manager_status 34".into(),
                        engine: "engine 35".into(),
                        is_self: false,
                    }],
                    stacks: vec![("stacks 39".into(), 7040)],
                    services: vec![cluster::SwarmService {
                        id: "id 43".into(),
                        name: "name 44".into(),
                        stack: "stack 45".into(),
                        mode: "mode 46".into(),
                        image: "image 47".into(),
                        ports: "ports 48".into(),
                        running: 7049,
                        desired: 7050,
                    }],
                    failing_tasks: vec![cluster::SwarmTask {
                        name: "name 53".into(),
                        node: "node 54".into(),
                        state: "state 55".into(),
                        error: "error 56".into(),
                    }],
                }),
                kube: Some(cluster::Kube {
                    tool: "tool 59".into(),
                    cluster_id: "cluster_id 60".into(),
                    nodes: vec![cluster::KubeNode {
                        name: "name 63".into(),
                        ready: false,
                        version: "version 65".into(),
                    }],
                    workloads: vec![cluster::Workload {
                        kind: cluster::WorkloadKind::StatefulSet,
                        namespace: "namespace 69".into(),
                        name: "name 70".into(),
                        ready: 7071,
                        desired: 7072,
                    }],
                    pods_total: 7073,
                    problem_pods: vec![cluster::Pod {
                        namespace: "namespace 76".into(),
                        name: "name 77".into(),
                        phase: "phase 78".into(),
                        restarts: 7079,
                        reason: "reason 80".into(),
                    }],
                }),
                kube_error: Some("kube_error 82".into()),
            },
            kernel: "kernel 83".into(),
            os_type: "os_type 84".into(),
            arch: "arch 85".into(),
            uptime_secs: Some(7087),
            load_avg: Some([0.25, 1.5, 2.0]),
            cpu_model: "cpu_model 90".into(),
            cpu_cores: Some(7092),
            cpu_core_kinds: vec![model::CoreKind {
                name: "name 95".into(),
                count: 7096,
            }],
            cpu_usage_pct: Some(98.5),
            memory: Some(model::Memory {
                total_kb: 7101,
                available_kb: 7102,
                swap_total_kb: 7103,
                swap_free_kb: 7104,
            }),
            disks: vec![model::Disk {
                filesystem: "filesystem 107".into(),
                mount: "mount 108".into(),
                total_kb: 7109,
                used_kb: 7110,
                available_kb: 7111,
            }],
            addresses: vec![model::NetAddr {
                interface: "interface 114".into(),
                family: "family 115".into(),
                address: "address 116".into(),
            }],
            sensors: vec![model::Sensor {
                kind: model::SensorKind::Fan,
                chip: "chip 120".into(),
                label: "label 121".into(),
                value: 122.5,
            }],
            sensors_note: Some("sensors_note 124".into()),
            has_bmc: true,
            bmc_error: Some(model::BmcError::NoAccess("bmc_error 127".into())),
            docker: model::Docker {
                unavailable: Some("unavailable 130".into()),
                runtime: "runtime 131".into(),
                containers: vec![model::Container {
                    id: "id 134".into(),
                    name: "name 135".into(),
                    image: "image 136".into(),
                    state: "state 137".into(),
                    status: "status 138".into(),
                    ports: "ports 139".into(),
                    stack: "stack 140".into(),
                    working_dir: "working_dir 141".into(),
                    config_files: "config_files 142".into(),
                    mounts_socket: true,
                    published: vec![model::PortMap {
                        host_ip: "host_ip 146".into(),
                        host_port: 247,
                        container_port: 248,
                        proto: "proto 149".into(),
                    }],
                    networks: vec![("networks 152".into(), "networks 153".into())],
                }],
            },
            listeners: vec![model::Listener {
                proto: "proto 156".into(),
                address: "address 157".into(),
                port: 258,
                process: "process 159".into(),
            }],
            rdp_only: false,
            ping_ms: Some(162.5),
            rdp_open: true,
            security: Some(model::Security {
                antivirus: vec![model::Antivirus {
                    name: "name 168".into(),
                    on: true,
                    up_to_date: Some(true),
                    version: Some("version 173".into()),
                    updated: Some("updated 175".into()),
                    age_days: Some(7177),
                }],
                firewall_profiles: vec![model::FirewallProfile {
                    name: "name 180".into(),
                    on: true,
                }],
                firewall_products: vec!["firewall_products 183".into()],
                app_control: Some(true),
            }),
            apps: Some(vec![model::App {
                name: "name 189".into(),
                version: "version 190".into(),
                publisher: "publisher 191".into(),
                installed: Some("installed 193".into()),
                size_kb: Some(7195),
                key: "key 196".into(),
                blocked: None,
            }]),
            features: Some(vec![
                features::Feature::new("Name-196", "title 197", 1).unwrap(),
            ]),
            features_error: Some("features_error 197".into()),
            gpus: vec![gpu::Gpu {
                name: "name 198".into(),
                pci: "pci 199".into(),
                vendor: "vendor 200".into(),
                driver: "driver 201".into(),
                vram_bytes: Some(7203),
                shared: false,
                vram_used_bytes: Some(7206),
                load_pct: Some(208.5),
                power_w: Some(210.5),
                power_limit_w: Some(212.5),
            }],
            gpu_live: vec![gpu::Gpu {
                name: "name 215".into(),
                pci: "pci 216".into(),
                vendor: "vendor 217".into(),
                driver: "driver 218".into(),
                vram_bytes: Some(7220),
                shared: true,
                vram_used_bytes: Some(7223),
                load_pct: Some(225.5),
                power_w: Some(227.5),
                power_limit_w: Some(229.5),
            }],
            sec_live: Some(security::LiveSec {
                meta: security::Meta {
                    version: 7233,
                    mode: "mode 234".into(),
                    uid: Some(7236),
                    user: "user 237".into(),
                    now: Some(7239),
                    via: "via 240".into(),
                    sha: "sha 241".into(),
                    self_stat: "self_stat 242".into(),
                    sudoers_stat: "sudoers_stat 243".into(),
                    sudoers_lines: vec!["sudoers_lines 245".into()],
                    helper: "helper 246".into(),
                },
                procs: vec![security::Proc {
                    pid: 7249,
                    user: "user 250".into(),
                    cpu: Some(252.5),
                    why: "why 253".into(),
                    exe: "exe 254".into(),
                    args: "args 255".into(),
                }],
                conns: vec![security::Conn {
                    outbound: false,
                    local: "local 259".into(),
                    remote_ip: "remote_ip 260".into(),
                    remote_port: 361,
                    process: "process 262".into(),
                    pid: Some(7264),
                }],
                mailq: Some(security::MailQueue {
                    tool: "tool 267".into(),
                    count: 7268,
                    senders: vec![("senders 271".into(), 7272)],
                }),
                noaccess: vec!["noaccess 274".into()],
            }),
            sec_slow: Some(security::SlowSec {
                meta: security::Meta {
                    version: 7278,
                    mode: "mode 279".into(),
                    uid: Some(7281),
                    user: "user 282".into(),
                    now: Some(7284),
                    via: "via 285".into(),
                    sha: "sha 286".into(),
                    self_stat: "self_stat 287".into(),
                    sudoers_stat: "sudoers_stat 288".into(),
                    sudoers_lines: vec!["sudoers_lines 290".into()],
                    helper: "helper 291".into(),
                },
                startup: vec![security::baseline::Entry {
                    kind: "kind 294".into(),
                    path: "path 295".into(),
                    line: "line 296".into(),
                    meta: "meta 297".into(),
                    sha: "sha 298".into(),
                }],
                keys: vec![security::AccountKey {
                    user: "user 301".into(),
                    shell: "shell 302".into(),
                    path: "path 303".into(),
                    kind: "kind 304".into(),
                    fingerprint: "fingerprint 305".into(),
                    comment: "comment 306".into(),
                    options: "options 307".into(),
                }],
                mounts: vec![("mounts 310".into(), "mounts 311".into())],
                sudo: vec![("sudo 314".into(), "sudo 315".into())],
                writable: vec![("writable 318".into(), "writable 319".into())],
                firewall: vec![security::Firewall {
                    kind: "kind 322".into(),
                    running: "running 323".into(),
                    saved: "saved 324".into(),
                    file: "file 325".into(),
                }],
                audits: vec![security::Audit {
                    path: "path 328".into(),
                    name: "name 329".into(),
                    status: "status 330".into(),
                    time: Some(7332),
                    lines: vec!["lines 334".into()],
                    lynis: Some((Some(7338), 7339, 7340)),
                }],
                apps: vec![security::App {
                    profile: "profile 343".into(),
                    version: "version 344".into(),
                    detail: "detail 345".into(),
                }],
                noaccess: vec!["noaccess 347".into()],
            }),
        }
    }

    fn full_snapshot() -> portainer::Snapshot {
        portainer::Snapshot {
            version: "version 349".into(),
            environments: vec![portainer::Environment {
                id: 7352,
                name: "name 353".into(),
                kind: 7354,
                url: "url 355".into(),
                up: Some(true),
                stacks: Some(7359),
                running: Some(7361),
                total: Some(7363),
            }],
            stacks: vec![portainer::Stack {
                id: 7366,
                name: "name 367".into(),
                kind: 7368,
                env: 7369,
                active: Some(true),
                deploying: false,
                failed: true,
                created: Some(7375),
                updated: Some(7377),
                created_by: "created_by 378".into(),
                updated_by: "updated_by 379".into(),
            }],
        }
    }

    fn hit() -> security::ioc::HuntHit {
        security::ioc::HuntHit {
            kind: "kind 381".into(),
            value: "value 382".into(),
            place: "place 383".into(),
            evidence: "evidence 384".into(),
        }
    }

    #[derive(Serialize)]
    struct Printed<R, H, S> {
        empty: R,
        full: R,
        hits: Vec<H>,
        snapshot: S,
    }

    /// The fixture is what was printed before these types existed (#302);
    /// the order of the fields counts too.
    #[test]
    fn output_stays_the_same() {
        let now = serde_json::to_string_pretty(&Printed {
            empty: HostReport::from(model::HostReport::default()),
            full: HostReport::from(full_report()),
            hits: vec![HuntHit::from(hit())],
            snapshot: Snapshot::from(full_snapshot()),
        })
        .unwrap();
        assert_eq!(now.trim(), FIXTURE.replace('\r', "").trim());
    }

    #[test]
    fn kinds_are_printed_as_before() {
        use cluster::WorkloadKind as W;
        use model::SensorKind as S;
        let sensors = [S::Temperature, S::Fan, S::FanPercent, S::Power].map(Print::print);
        assert_eq!(sensors, ["Temperature", "Fan", "FanPercent", "Power"]);
        let loads = [W::Deployment, W::StatefulSet, W::DaemonSet].map(Print::print);
        assert_eq!(loads, ["Deployment", "StatefulSet", "DaemonSet"]);
    }
}
