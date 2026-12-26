//! Read-only macOS diagnostics. IPC exposes measurements, never command output,
//! network identifiers, socket addresses or caller-selected destinations.
use hengentos_control::command::{CommandRunner, CommandSpec, SystemRunner};
use learnforge_core::unix_seconds_now;
use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::Mutex;

const WIFI: &str = r#"
ObjC.import('CoreWLAN');
const i = $.CWWiFiClient.sharedWiFiClient.interface;
const c = i.wlanChannel;
[ObjC.unwrap(i.interfaceName), i.rssiValue, i.noiseMeasurement, i.transmitRate,
 c.channelNumber, c.channelWidth, c.channelBand, i.security].join(' ')
"#;

fn run(r: &dyn CommandRunner, path: &str, args: &[&str], seconds: u64) -> Option<String> {
    let output = r
        .run(&CommandSpec::new(Path::new(path), args, seconds))
        .ok()?;
    output.success().then_some(output.stdout)
}

fn route(r: &dyn CommandRunner) -> Option<String> {
    run(r, "/sbin/route", &["-n", "get", "default"], 3)
}

fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix(name).map(str::trim))
}

#[derive(Serialize, Debug)]
pub struct Wifi {
    band: &'static str,
    channel: u16,
    width: Option<u16>,
    signal: Option<i16>,
    noise: Option<i16>,
    link_mbps: Option<f64>,
    security: Option<&'static str>,
}

fn wifi(text: &str, interface: &str) -> Option<Wifi> {
    let mut fields = text.split_whitespace();
    if fields.next()? != interface {
        return None;
    }
    let dbm = |s: &str| s.parse::<i16>().ok().filter(|x| (-127..0).contains(x));
    let signal = dbm(fields.next()?);
    let noise = dbm(fields.next()?);
    let link_mbps = fields
        .next()?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.);
    let channel = fields.next()?.parse().ok().filter(|n| *n > 0)?;
    let width = match fields.next()? {
        "1" => Some(20),
        "2" => Some(40),
        "3" => Some(80),
        "4" => Some(160),
        _ => None,
    };
    let band = match fields.next()? {
        "1" => "2.4",
        "2" => "5",
        "3" => "6",
        _ => return None,
    };
    // CWSecurity values from CoreWLANTypes.h. Missing/redacted is not an open network.
    let security = match fields.next() {
        Some("0") => Some("open"),
        Some("1" | "6") => Some("WEP"),
        Some("2" | "7") => Some("WPA"),
        Some("3" | "8") => Some("WPA/WPA2"),
        Some("4" | "9") => Some("WPA2"),
        Some("11" | "12") => Some("WPA3"),
        Some("13") => Some("WPA2/WPA3"),
        Some("14" | "15") => Some("OWE"),
        _ => None,
    };
    Some(Wifi {
        security,
        band,
        channel,
        width,
        signal,
        noise,
        link_mbps,
    })
}

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Listeners {
    loopback: usize,
    other: usize,
}

// lsof -Fn emits one n<address>:<port> per visible listening file descriptor.
// A missing/empty result is inconclusive. Discard all process and descriptor data.
fn listeners(text: &str) -> Option<Listeners> {
    let mut counts = Listeners::default();
    for socket in text.lines().filter_map(|line| line.strip_prefix('n')) {
        let (addr, port) = socket.rsplit_once(':')?;
        port.parse::<u16>().ok()?;
        let host = addr
            .trim_start_matches('[')
            .trim_end_matches(']')
            .split('%')
            .next()?;
        let local = host != "*" && host.parse::<IpAddr>().ok()?.to_canonical().is_loopback();
        if local {
            counts.loopback += 1;
        } else {
            counts.other += 1;
        }
    }
    (counts.loopback + counts.other > 0).then_some(counts)
}

fn firewall(text: &str) -> Option<bool> {
    match text.split_once("State = ")?.1.split_once(')')?.0 {
        "0" => Some(false),
        "1" | "2" => Some(true),
        _ => None,
    }
}

#[derive(Serialize, Debug)]
pub struct LocalReport {
    at: i64,
    ipv4_route: bool,
    wifi: Option<Wifi>,
    firewall: Option<bool>,
    listeners: Option<Listeners>,
    airdrop: Option<&'static str>,
    can_ping: bool,
}

fn gateway(routes: &str) -> Option<Ipv4Addr> {
    // Skip tunnels, public hops and unexpected values. No host comes from JS.
    let interface = field(routes, "interface:")?.strip_prefix("en")?;
    interface.parse::<u16>().ok()?;
    let ip = field(routes, "gateway:")?.parse::<Ipv4Addr>().ok()?;
    ip.is_private().then_some(ip)
}

fn inspect(r: &dyn CommandRunner) -> LocalReport {
    let routes = route(r).unwrap_or_default();
    let interface = field(&routes, "interface:");
    let wifi = interface.and_then(|name| {
        wifi(
            &run(
                r,
                "/usr/bin/osascript",
                &["-l", "JavaScript", "-e", WIFI],
                4,
            )?,
            name,
        )
    });
    let firewall = run(
        r,
        "/usr/libexec/ApplicationFirewall/socketfilterfw",
        &["--getglobalstate"],
        4,
    )
    .and_then(|s| firewall(&s));
    let listeners = run(
        r,
        "/usr/sbin/lsof",
        &["-nP", "-iTCP", "-sTCP:LISTEN", "-Fn"],
        4,
    )
    .and_then(|s| listeners(&s));
    let discoverable = run(
        r,
        "/usr/bin/defaults",
        &["read", "com.apple.sharingd", "DiscoverableMode"],
        3,
    );
    let airdrop = match discoverable.as_deref().map(str::trim) {
        Some("Everyone") => Some("everyone"),
        Some("Contacts Only" | "ContactsOnly") => Some("contacts"),
        Some("Off") => Some("off"),
        _ => None,
    };
    LocalReport {
        at: unix_seconds_now(),
        ipv4_route: interface.is_some(),
        wifi,
        firewall,
        listeners,
        airdrop,
        can_ping: gateway(&routes).is_some(),
    }
}

#[derive(Serialize, Debug)]
pub struct Speed {
    at: i64,
    down: f64,
    up: f64,
    down_rpm: Option<f64>,
    up_rpm: Option<f64>,
}

fn speed(text: &str) -> Option<Speed> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let positive = |key: &str| json.get(key)?.as_f64().filter(|v| v.is_finite() && *v > 0.);
    Some(Speed {
        at: unix_seconds_now(),
        down: positive("dl_throughput")? / 1e6,
        up: positive("ul_throughput")? / 1e6,
        down_rpm: positive("dl_responsiveness"),
        up_rpm: positive("ul_responsiveness"),
    })
}

const SAMPLES: usize = 16;
#[derive(Serialize, Debug)]
pub struct Latency {
    at: i64,
    samples: [Option<f64>; SAMPLES],
}

fn latency(text: &str) -> Option<Latency> {
    let mut samples = [None; SAMPLES];
    for line in text.lines() {
        let Some((_, seq)) = line.split_once("icmp_seq=") else {
            continue;
        };
        let Some((_, time)) = line.split_once("time=") else {
            continue;
        };
        let index: usize = seq.split_whitespace().next()?.parse().ok()?;
        let ms: f64 = time.split_whitespace().next()?.parse().ok()?;
        if ms.is_finite() && ms >= 0. {
            *samples.get_mut(index)? = Some(ms);
        }
    }
    samples.iter().any(Option::is_some).then_some(Latency {
        at: unix_seconds_now(),
        samples,
    })
}

fn runner() -> Result<SystemRunner, &'static str> {
    std::env::home_dir()
        .map(|p| SystemRunner::new(&p))
        .ok_or("unavailable")
}

#[tauri::command]
pub async fn network_local() -> Result<LocalReport, &'static str> {
    tauri::async_runtime::spawn_blocking(|| Ok(inspect(&runner()?)))
        .await
        .map_err(|_| "unavailable")?
}

// One manual measurement across all windows. A closed tab cannot start a second
// transfer until the first worker exits. SystemRunner reaps timed-out children.
static MEASURING: Mutex<()> = Mutex::new(());
async fn measure<T: Send + 'static>(
    f: fn(&dyn CommandRunner) -> Option<T>,
) -> Result<T, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = MEASURING.try_lock().map_err(|_| "busy")?;
        f(&runner()?).ok_or("unavailable")
    })
    .await
    .map_err(|_| "unavailable")?
}

#[tauri::command]
pub async fn network_router_latency() -> Result<Latency, &'static str> {
    measure(|r| {
        let ip = gateway(&route(r)?)?;
        let output = run(
            r,
            "/sbin/ping",
            &[
                "-n",
                "-i",
                "0.25",
                "-c",
                &SAMPLES.to_string(),
                "-W",
                "1000",
                &ip.to_string(),
            ],
            8,
        )?;
        if gateway(&route(r)?)? != ip {
            return None;
        }
        latency(&output)
    })
    .await
}

#[tauri::command]
pub async fn network_speed() -> Result<Speed, &'static str> {
    measure(|r| {
        speed(&run(
            r,
            "/usr/bin/networkQuality",
            &["-s", "-M", "20", "-c"],
            30,
        )?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use hengentos_control::command::{CommandError, CommandOutput};

    struct Fake;
    impl CommandRunner for Fake {
        fn run(&self, cmd: &CommandSpec) -> Result<CommandOutput, CommandError> {
            assert!(cmd.timeout.as_secs() <= 4);
            let stdout = match cmd.program.to_str().unwrap() {
                "/sbin/route" => "gateway: 10.9.8.7\ninterface: en7",
                "/usr/bin/osascript" => "en7 -58 -88 433 44 3 2",
                "/usr/bin/defaults" => "Everyone",
                "/usr/sbin/lsof" => "p88\nf7\nn10.9.8.7:43210",
                "/usr/libexec/ApplicationFirewall/socketfilterfw" => {
                    return Err(CommandError::TimedOut);
                }
                _ => panic!("local inspection must not send probes"),
            };
            Ok(CommandOutput {
                exit_code: Some(0),
                stdout: stdout.to_owned(),
                stderr: "PRIVATE_FIXTURE".into(),
            })
        }
    }

    #[test]
    fn local_report_has_no_identifiers_or_raw_errors() {
        let r = inspect(&Fake);
        assert_eq!(r.airdrop, Some("everyone"));
        assert_eq!(r.firewall, None);
        assert!(r.can_ping);
        assert_eq!(r.wifi.as_ref().unwrap().width, Some(80));
        let json = serde_json::to_string(&r).unwrap();
        for secret in ["en7", "10.9.8.7", "43210", "PRIVATE_FIXTURE"] {
            assert!(!json.contains(secret));
        }
    }

    #[test]
    fn skip_tunnels_public_hops_and_untrusted_input() {
        for invalid in [
            "interface: en0\ngateway: 203.0.113.2",
            "interface: utun3\ngateway: 10.1.1.1",
            "interface: en0\ngateway: -a",
            "",
        ] {
            assert!(gateway(invalid).is_none());
        }
    }

    #[test]
    fn unavailable_wifi_is_not_a_zero_signal() {
        assert!(wifi("en1 -50 -90 500 44 3 2", "en2").is_none());
        assert!(wifi("en1 0 0 0 0 0 0", "en1").is_none());
        let w = wifi("en1 0 0 0 6 1 1", "en1").unwrap();
        assert_eq!((w.signal, w.noise, w.link_mbps), (None, None, None));
        assert_eq!(w.band, "2.4");
    }

    #[test]
    fn count_visible_loopback_and_other_listeners() {
        let table = "p33\nf12\nn127.0.0.2:8080\nf7\nn[::1]:9090\nn*:8888\nn[fe80::a%en0]:8080\nn[::ffff:127.0.0.1]:9999";
        assert_eq!(
            listeners(table),
            Some(Listeners {
                loopback: 3,
                other: 2
            })
        );
        assert_eq!(
            listeners("n127.0.0.1:1234"),
            Some(Listeners {
                loopback: 1,
                other: 0
            })
        );
    }

    #[test]
    fn empty_or_malformed_success_does_not_imply_no_exposure() {
        for output in ["", "p33\nf12", "ntruncated", "n*:8888\nninvalid:7000"] {
            assert_eq!(listeners(output), None);
        }
    }

    #[test]
    fn missing_security_is_not_an_open_network() {
        for (raw, expected) in [
            ("0", Some("open")),
            ("4", Some("WPA2")),
            ("11", Some("WPA3")),
            ("unknown", None),
        ] {
            assert_eq!(
                wifi(&format!("en0 -65 -89 500 48 3 2 {raw}"), "en0")
                    .unwrap()
                    .security,
                expected
            );
        }
    }

    #[test]
    fn unknown_firewall_is_not_off() {
        assert_eq!(firewall("Firewall is disabled. (State = 0)"), Some(false));
        assert_eq!(firewall("Firewall is enabled. (State = 1)"), Some(true));
        assert_eq!(firewall("unknown"), None);
    }

    #[test]
    fn lost_packets_leave_gaps_and_no_replies_give_no_estimate() {
        let r=latency("reply icmp_seq=0 ttl=64 time=1.25 ms\nRequest timeout\nreply icmp_seq=2 ttl=64 time=30 ms").unwrap();
        assert_eq!(r.samples[..3], [Some(1.25), None, Some(30.)]);
        assert!(latency("Request timeout").is_none());
    }

    #[test]
    fn convert_bits_to_mbps_and_drop_metadata() {
        let s=speed(r#"{"dl_throughput":120500000,"ul_throughput":15500000,"dl_responsiveness":840,"ul_responsiveness":0,"test_endpoint":"HIDDEN"}"#).unwrap();
        assert_eq!(
            (s.down, s.up, s.down_rpm, s.up_rpm),
            (120.5, 15.5, Some(840.), None)
        );
        assert!(!serde_json::to_string(&s).unwrap().contains("HIDDEN"));
        assert!(speed(r#"{"dl_throughput":1}"#).is_none());
        assert!(speed(r#"{"dl_throughput":0,"ul_throughput":100}"#).is_none());
        assert!(speed("oops").is_none());
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "manual smoke on a Mac with Wi-Fi and a private IPv4 gateway"]
fn local_wifi_smoke() {
    let report = tauri::async_runtime::block_on(network_local()).expect("local check");
    assert!(report.wifi.is_some(), "Wi-Fi metrics unavailable");
    assert!(report.listeners.is_some(), "socket table unavailable");
    assert!(report.firewall.is_some(), "firewall unavailable");
    assert!(report.can_ping, "no eligible local gateway");
    let result = tauri::async_runtime::block_on(network_router_latency()).expect("gateway check");
    assert!(result.samples.iter().any(Option::is_some));
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "manual test only: transfers data using Apple's networkQuality service"]
fn apple_speed_smoke() {
    let measurement = tauri::async_runtime::block_on(network_speed()).expect("speed check");
    assert!(measurement.down > 0. && measurement.up > 0.);
}
