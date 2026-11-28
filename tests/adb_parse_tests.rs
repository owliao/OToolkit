use openidea_android_otoolkit::adb::{parse_adb_devices_l, parse_device_ip};
use openidea_android_otoolkit::models::{DeviceState, DeviceTransport};

const FIXTURE_MIXED_UNIX: &str = include_str!("fixtures/adb/devices_mixed_unix.txt");
const FIXTURE_DAEMON_NOISE: &str = include_str!("fixtures/adb/devices_windows_crlf_daemon.txt");
const FIXTURE_NO_PERMS: &str = include_str!("fixtures/adb/devices_linux_no_permissions.txt");
const FIXTURE_IP_ROUTE: &str = include_str!("fixtures/adb/ip_route_multi_nic.txt");
const FIXTURE_IP_ADDR_WLAN0: &str = include_str!("fixtures/adb/ip_addr_wlan0.txt");

#[test]
fn parses_mixed_usb_wifi_emulator_and_states() {
    let devices = parse_adb_devices_l(FIXTURE_MIXED_UNIX);
    assert_eq!(devices.len(), 6);

    assert_eq!(devices[0].serial, "3A121FDH300012");
    assert_eq!(devices[0].state, DeviceState::Device);
    assert_eq!(devices[0].transport, DeviceTransport::Usb);
    assert_eq!(devices[0].model.as_deref(), Some("Pixel 8 Pro"));
    assert_eq!(devices[0].product.as_deref(), Some("husky"));
    assert_eq!(devices[0].device_name.as_deref(), Some("husky"));
    assert_eq!(devices[0].transport_id.as_deref(), Some("1"));

    assert_eq!(devices[1].serial, "192.168.1.23:5555");
    assert_eq!(devices[1].state, DeviceState::Device);
    assert_eq!(
        devices[1].transport,
        DeviceTransport::Wifi {
            host: "192.168.1.23".into(),
            port: 5555
        }
    );
    assert_eq!(devices[1].model.as_deref(), Some("Galaxy S24 Ultra"));

    assert_eq!(devices[2].serial, "emulator-5554");
    assert_eq!(devices[2].state, DeviceState::Device);
    assert_eq!(devices[2].transport, DeviceTransport::Emulator);
    assert_eq!(devices[2].model.as_deref(), Some("Medium Phone API 37"));

    assert_eq!(devices[3].serial, "R5CT30ABCDE");
    assert_eq!(devices[3].state, DeviceState::Unauthorized);
    assert_eq!(devices[3].transport, DeviceTransport::Usb);
    assert_eq!(devices[3].transport_id.as_deref(), Some("4"));

    assert_eq!(devices[4].serial, "192.168.1.88:37421");
    assert_eq!(devices[4].state, DeviceState::Offline);
    assert_eq!(
        devices[4].transport,
        DeviceTransport::Wifi {
            host: "192.168.1.88".into(),
            port: 37421
        }
    );

    assert_eq!(devices[5].serial, "ZY2244AABB");
    assert_eq!(devices[5].state, DeviceState::Recovery);
    assert_eq!(devices[5].model.as_deref(), Some("Moto G7"));
}

#[test]
fn parses_windows_crlf_and_daemon_startup_noise() {
    let crlf_payload = FIXTURE_DAEMON_NOISE.replace('\n', "\r\n");
    let devices = parse_adb_devices_l(&crlf_payload);
    assert_eq!(devices.len(), 2);

    assert_eq!(devices[0].serial, "emulator-5554");
    assert_eq!(devices[0].transport, DeviceTransport::Emulator);
    assert_eq!(devices[0].model.as_deref(), Some("Pixel 7 Pro API 35"));
    assert_eq!(devices[0].transport_id.as_deref(), Some("1"));

    assert_eq!(devices[1].serial, "10.0.0.42:5555");
    assert_eq!(
        devices[1].transport,
        DeviceTransport::Wifi {
            host: "10.0.0.42".into(),
            port: 5555
        }
    );
    assert_eq!(devices[1].model.as_deref(), Some("Pixel 7 Pro"));
}

#[test]
fn parses_linux_no_permissions_without_losing_transport_id() {
    let devices = parse_adb_devices_l(FIXTURE_NO_PERMS);
    assert_eq!(devices.len(), 2);

    assert_eq!(devices[0].serial, "3A121FDH300099");
    assert_eq!(devices[0].state, DeviceState::NoPermissions);
    assert_eq!(devices[0].transport, DeviceTransport::Usb);
    assert_eq!(devices[0].transport_id.as_deref(), Some("7"));

    assert_eq!(devices[1].serial, "0123456789ABCDEF");
    assert_eq!(devices[1].state, DeviceState::NoPermissions);
    assert_eq!(devices[1].transport_id.as_deref(), Some("8"));
}

#[test]
fn handles_empty_header_only_and_unknown_states() {
    assert!(parse_adb_devices_l("").is_empty());
    assert!(parse_adb_devices_l("List of devices attached\r\n\r\n").is_empty());

    let sideload = parse_adb_devices_l("List of devices attached\nABC123\tsideload\n");
    assert_eq!(sideload.len(), 1);
    assert_eq!(sideload[0].state, DeviceState::Unknown("sideload".into()));
}

#[test]
fn parse_device_ip_prefers_wlan0_over_other_interfaces() {
    let ip = parse_device_ip(FIXTURE_IP_ROUTE, Some(FIXTURE_IP_ADDR_WLAN0));
    assert_eq!(ip.as_deref(), Some("192.168.1.23"));
}

#[test]
fn parse_device_ip_falls_back_to_private_route_then_wlan0_addr() {
    let no_wlan_route = "127.0.0.0/8 dev lo proto kernel scope link src 127.0.0.1\r\n\
                         169.254.0.0/16 dev dummy0 src 169.254.1.5\r\n\
                         10.20.30.0/24 dev eth0 proto kernel scope link src 10.20.30.40\r\n";
    assert_eq!(
        parse_device_ip(no_wlan_route, Some(FIXTURE_IP_ADDR_WLAN0)).as_deref(),
        Some("10.20.30.40")
    );

    let loopback_only = "127.0.0.0/8 dev lo proto kernel scope link src 127.0.0.1\n";
    assert_eq!(
        parse_device_ip(loopback_only, Some(FIXTURE_IP_ADDR_WLAN0)).as_deref(),
        Some("192.168.50.104")
    );

    assert_eq!(parse_device_ip("", None), None);
}
