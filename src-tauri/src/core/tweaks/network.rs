//! Red: limitación multimedia, Nagle por interfaz y cambio rápido de DNS.
//! Solo adaptadores físicos conectados; nada de drivers, firewall ni `hosts`.

use crate::core::backup::{Hive, Target};
use crate::core::platform::{NetAdapter, SystemApi};
use crate::core::tweaks::registry::{DesiredValue, RegWrite, RegistryTweak};
use crate::core::tweaks::{Change, Desired, Meta, OptimizationTweak, Requirements, RiskLevel, TweakError};

pub const DNS_GROUP: &str = "dns";
/// `SetInterfaceDnsSettings` existe desde Windows 10 2004.
const DNS_MIN_BUILD: u32 = 19041;

const fn meta(id: &'static str, risk: RiskLevel, requirements: Requirements, needs_reboot: bool) -> Meta {
    Meta { id, risk, anticheat_safe: true, requirements, needs_reboot }
}

pub const THROTTLING: RegistryTweak = RegistryTweak {
    meta: meta("network.throttling.disable", RiskLevel::Safe, Requirements::NONE, true),
    writes: &[RegWrite {
        hive: Hive::HKLM,
        path: r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
        value: "NetworkThrottlingIndex",
        desired: DesiredValue::Dword(u32::MAX),
        absent_ok: false,
    }],
};

fn adapters(sys: &dyn SystemApi, id: &'static str) -> Result<Vec<NetAdapter>, TweakError> {
    sys.network_adapters().map_err(TweakError::io(id))
}

/// Desactiva el algoritmo de Nagle (y el ACK retrasado) en cada interfaz activa.
pub struct NagleTweak {
    pub meta: Meta,
}

impl OptimizationTweak for NagleTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        Ok(adapters(sys, self.meta.id)?
            .iter()
            .flat_map(|a| {
                let path = format!(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{}", a.guid);
                ["TcpAckFrequency", "TCPNoDelay"]
                    .map(|value| Change::registry(Hive::HKLM, &path, value, DesiredValue::Dword(1), false))
            })
            .collect())
    }
}

pub const NAGLE: NagleTweak = NagleTweak { meta: meta("network.tcp.nagle", RiskLevel::Moderate, Requirements::NONE, true) };

/// Una opción de DNS para todas las interfaces activas (IPv4 e IPv6).
pub struct DnsTweak {
    pub meta: Meta,
    pub v4: &'static [&'static str],
    pub v6: &'static [&'static str],
}

impl OptimizationTweak for DnsTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn group(&self) -> Option<&'static str> {
        Some(DNS_GROUP)
    }

    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        Ok(adapters(sys, self.meta.id)?
            .into_iter()
            .flat_map(|a| {
                [(false, self.v4), (true, self.v6)].map(|(ipv6, servers)| Change {
                    target: Target::Dns { interface: a.guid.clone(), ipv6 },
                    desired: Desired::Dns(servers),
                })
            })
            .collect())
    }
}

const fn dns(id: &'static str, v4: &'static [&'static str], v6: &'static [&'static str]) -> DnsTweak {
    let requirements = Requirements { min_windows_build: Some(DNS_MIN_BUILD), ..Requirements::NONE };
    DnsTweak { meta: meta(id, RiskLevel::Safe, requirements, false), v4, v6 }
}

pub const DNS_CLOUDFLARE: DnsTweak = dns(
    "network.dns.cloudflare",
    &["1.1.1.1", "1.0.0.1"],
    &["2606:4700:4700::1111", "2606:4700:4700::1001"],
);

pub const DNS_GOOGLE: DnsTweak = dns(
    "network.dns.google",
    &["8.8.8.8", "8.8.4.4"],
    &["2001:4860:4860::8888", "2001:4860:4860::8844"],
);

pub const DNS_AUTOMATIC: DnsTweak = dns("network.dns.automatic", &[], &[]);
