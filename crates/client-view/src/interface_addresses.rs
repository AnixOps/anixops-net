//! 组网虚拟地址在系统隧道网卡上的期望集合（`docs/architecture/mesh-client.md`「隧道网卡上的组网地址」）：
//! 从 `mesh_status` 的 `tunnel.addresses`（引擎自动取得的地址，带前缀长度）与各已加入网络的 `self.address`、`self.addressV6`
//! 得出网卡应带的地址、与主机现带地址的差，各平台只照此增删。
//!
//! 纯函数，无 I/O。地址只在私有地址白名单内才收（10/8、172.16/12、192.168/16、100.64/10、fc00::/7），环回、链路本地、
//! 198.18/15、未指定地址和比白名单更宽的前缀一律丢弃。

use serde_json::{json, Value};
use std::net::IpAddr;

/// 前缀的取法：`AsGiven` 保留内核给出的前缀（系统 VPN：iOS/macOS 的隧道设置、Android 的 VpnService）；`Host` 一律取主机长度
/// （/32、/128，桌面网卡，不产生直连路由，路由由引擎另给）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    AsGiven,
    Host,
}

impl Mode {
    /// `host` 为主机长度，其余（含缺省）为 `as_given`。
    pub fn parse(text: Option<&str>) -> Self {
        if text == Some("host") {
            Self::Host
        } else {
            Self::AsGiven
        }
    }
}

/// 丢弃条目的原因编号。
const UNREADABLE: &str = "unreadable";
const NOT_PRIVATE: &str = "not_private";
const PREFIX_TOO_WIDE: &str = "prefix_too_wide";

fn host_length(address: &IpAddr) -> u8 {
    if address.is_ipv4() {
        32
    } else {
        128
    }
}

/// 读取 `ip` 或 `ip/长度`（不检查白名单）；无长度时为主机长度。
fn parse(text: &str) -> Option<(IpAddr, u8)> {
    let text = text.trim();
    match text.split_once('/') {
        Some((address, length)) => {
            let address = address.trim().parse::<IpAddr>().ok()?;
            let length = length.trim();
            if length.is_empty() || !length.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let length = length.parse::<u8>().ok()?;
            (length <= host_length(&address)).then_some((address, length))
        }
        None => {
            let address = text.parse::<IpAddr>().ok()?;
            Some((address, host_length(&address)))
        }
    }
}

/// 地址所在的白名单范围的前缀长度（该范围本身的宽度）；不在白名单内为 `None`。
fn private_width(address: &IpAddr) -> Option<u8> {
    match address {
        IpAddr::V4(address) => {
            let value = u32::from(*address);
            super::mesh_address::PRIVATE
                .iter()
                .find(|(base, wide)| value & super::mesh_address::mask(*wide) == *base)
                .map(|(_, wide)| *wide)
        }
        IpAddr::V6(address) => ((u128::from(*address) >> 121) == 0x7e).then_some(7),
    }
}

/// 一条地址的检查：通过时给出规范形式，否则给出丢弃原因。
fn accept(text: &str, mode: Mode) -> Result<(IpAddr, u8), &'static str> {
    let (address, length) = parse(text).ok_or(UNREADABLE)?;
    let wide = private_width(&address).ok_or(NOT_PRIVATE)?;
    if length < wide {
        return Err(PREFIX_TOO_WIDE);
    }
    Ok((
        address,
        match mode {
            Mode::Host => host_length(&address),
            Mode::AsGiven => length,
        },
    ))
}

fn key(entry: &(IpAddr, u8)) -> (u8, u128, u8) {
    match entry.0 {
        IpAddr::V4(address) => (0, u128::from(u32::from(address)), entry.1),
        IpAddr::V6(address) => (1, u128::from(address), entry.1),
    }
}

fn text((address, length): &(IpAddr, u8)) -> String {
    format!("{address}/{length}")
}

/// 网络是否已加入（`joined`、`joining`、`partial`）：静态地址在还在连接对端时就已属于本机。
fn running(status: &Value) -> bool {
    matches!(
        status
            .get("network")
            .and_then(|network| network.get("state"))
            .and_then(Value::as_str),
        Some("joined" | "joining" | "partial")
    )
}

/// 期望集合：`sources` 按优先级排列，同一 IP 只取先出现的一条（所以 `tunnel.addresses` 的前缀压过 `self.address` 的裸地址）。
/// 返回排序后的地址（IPv4 在前）与丢弃原因（排序、去重）。
pub fn wanted_of<'a>(
    sources: impl IntoIterator<Item = &'a str>,
    mode: Mode,
) -> (Vec<(IpAddr, u8)>, Vec<&'static str>) {
    let mut found: Vec<(IpAddr, u8)> = Vec::new();
    let mut ignored: Vec<&'static str> = Vec::new();
    for source in sources {
        match accept(source, mode) {
            Ok(entry) => {
                if !found.iter().any(|known| known.0 == entry.0) {
                    found.push(entry);
                }
            }
            Err(reason) => {
                if !ignored.contains(&reason) {
                    ignored.push(reason);
                }
            }
        }
    }
    found.sort_by_key(key);
    ignored.sort_unstable();
    (found, ignored)
}

fn strings(value: Option<&Value>) -> impl Iterator<Item = &str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// `tunnel.addresses` 的条目：内核自动取得的地址。
pub fn tunnel_sources(status: &Value) -> impl Iterator<Item = &str> {
    strings(
        status
            .get("tunnel")
            .and_then(|tunnel| tunnel.get("addresses")),
    )
}

/// 一个应答里本机自己的地址（`self.address`、`self.addressV6`），网络未加入时没有。
pub fn own_sources(status: &Value) -> Vec<&str> {
    if !running(status) {
        return Vec::new();
    }
    ["address", "addressV6"]
        .iter()
        .filter_map(|name| {
            status
                .get("self")
                .and_then(|own| own.get(*name))
                .and_then(Value::as_str)
        })
        .collect()
}

/// `view.interface_addresses`。参数：`status`（`mesh_status` 的应答）、`networks`（其余网络各自的应答，只读 `network.state` 与
/// `self`，可省略）、`fixed`（用户自己配置里的固定地址，可省略）、`applied`（主机认为网卡现带的地址）、`mode`（`as_given` 或 `host`，
/// 缺省 `as_given`）。
/// 应答：`{ wanted, add, remove, version, ready, ignored }`。应答没有 `tunnel`（引擎没起、`unsupported` 或轮询失败）时 `ready` 为
/// `false`，其余为空：什么都不加，也不删。
pub fn interface_addresses(args: &Value) -> Value {
    let status = args.get("status").unwrap_or(&Value::Null);
    let mode = Mode::parse(args.get("mode").and_then(Value::as_str));
    let Some(tunnel) = status.get("tunnel").filter(|tunnel| tunnel.is_object()) else {
        return json!({
            "wanted": [], "add": [], "remove": [], "version": null, "ready": false, "ignored": [],
        });
    };
    let mut sources: Vec<&str> = tunnel_sources(status).collect();
    sources.extend(strings(args.get("fixed")));
    for other in std::iter::once(status).chain(
        args.get("networks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten(),
    ) {
        sources.extend(own_sources(other));
    }
    let (wanted, ignored) = wanted_of(sources, mode);
    // 现带的地址按同一规范形式比较；读不出的条目无从删除，不计。
    let mut applied: Vec<(IpAddr, u8)> = strings(args.get("applied")).filter_map(parse).collect();
    applied.sort_by_key(key);
    applied.dedup();
    let add: Vec<String> = wanted
        .iter()
        .filter(|entry| !applied.contains(entry))
        .map(text)
        .collect();
    let remove: Vec<String> = applied
        .iter()
        .filter(|entry| !wanted.contains(entry))
        .map(text)
        .collect();
    json!({
        "wanted": wanted.iter().map(text).collect::<Vec<_>>(),
        "add": add,
        "remove": remove,
        "version": tunnel.get("routesVersion").and_then(Value::as_u64),
        "ready": true,
        "ignored": ignored,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sample_gets_the_answer_it_lists() {
        let samples: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/interface_addresses.json")).unwrap();
        assert!(samples.len() >= 15, "the samples are missing");
        for sample in &samples {
            assert_eq!(sample["command"], "view.interface_addresses");
            assert_eq!(
                interface_addresses(&sample["args"]),
                sample["answer"],
                "{sample}"
            );
        }
    }

    #[test]
    fn the_command_is_reached_through_the_view_door() {
        let samples: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/interface_addresses.json")).unwrap();
        for sample in &samples {
            let answer = crate::invoke("view.interface_addresses", &sample["args"]).unwrap();
            assert_eq!(answer.as_ref(), Ok(&sample["answer"]));
        }
    }

    #[test]
    fn nothing_outside_the_private_ranges_is_accepted() {
        for text in [
            "0.0.0.0",
            "127.0.0.1/8",
            "169.254.1.1/16",
            "198.18.0.1/24",
            "192.0.2.5/24",
            "8.8.8.8/32",
            "::1",
            "::",
            "fe80::1/64",
            "2001:db8::5/64",
            "100.128.0.1/10",
        ] {
            assert_eq!(accept(text, Mode::AsGiven), Err(NOT_PRIVATE), "{text}");
        }
        assert_eq!(accept("10.0.0.1/7", Mode::AsGiven), Err(PREFIX_TOO_WIDE));
        assert_eq!(accept("100.64.0.1/9", Mode::AsGiven), Err(PREFIX_TOO_WIDE));
        assert_eq!(accept("fd00::5/6", Mode::AsGiven), Err(PREFIX_TOO_WIDE));
        for text in [
            "",
            "ten",
            "10.0.0.1/",
            "10.0.0.1/33",
            "10.0.0.1/-1",
            "fd00::1/129",
        ] {
            assert_eq!(accept(text, Mode::AsGiven), Err(UNREADABLE), "{text}");
        }
    }

    #[test]
    fn one_address_is_one_entry_and_the_given_prefix_wins_over_a_bare_one() {
        let (found, _) = wanted_of(
            ["10.144.0.9/24", "10.144.0.9", "10.144.0.9/16"],
            Mode::AsGiven,
        );
        assert_eq!(
            found.iter().map(text).collect::<Vec<_>>(),
            ["10.144.0.9/24"]
        );
        let (found, _) = wanted_of(["10.144.0.9/24", "10.144.0.9"], Mode::Host);
        assert_eq!(
            found.iter().map(text).collect::<Vec<_>>(),
            ["10.144.0.9/32"]
        );
    }
}
