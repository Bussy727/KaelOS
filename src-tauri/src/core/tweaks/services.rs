//! Tweaks de servicios. Nunca anti-cheats: `platform::services` los rechaza y
//! el catálogo lo comprueba en tests.

use crate::core::backup::Target;
use crate::core::platform::SystemApi;
use crate::core::tweaks::{Change, Desired, Meta, OptimizationTweak, Requirements, RiskLevel, TweakError};

/// Deshabilita y detiene un servicio. Si no está instalado, no se ofrece.
#[derive(Debug, Clone, Copy)]
pub struct ServiceDisableTweak {
    pub meta: Meta,
    pub service: &'static str,
}

impl OptimizationTweak for ServiceDisableTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        let installed = sys.service_config(self.service).map_err(TweakError::io(self.meta.id))?.is_some();
        Ok(installed
            .then(|| Change { target: Target::Service { name: self.service.into() }, desired: Desired::ServiceDisabled })
            .into_iter()
            .collect())
    }
}

/// Como `ServiceDisableTweak`, para varios servicios del mismo asunto: solo se
/// tocan los que existen en este equipo y todos o ninguno (flujo común del trait).
#[derive(Debug, Clone, Copy)]
pub struct ServicesDisableTweak {
    pub meta: Meta,
    pub services: &'static [&'static str],
}

impl OptimizationTweak for ServicesDisableTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        let mut out = Vec::new();
        for name in self.services {
            if sys.service_config(name).map_err(TweakError::io(self.meta.id))?.is_some() {
                out.push(Change { target: Target::Service { name: (*name).into() }, desired: Desired::ServiceDisabled });
            }
        }
        Ok(out)
    }
}

/// Telemetría de diagnóstico. `Moderate`: afecta a Insider, Feedback Hub y a
/// los logros de algunos juegos de Xbox.
pub const DIAGTRACK: ServiceDisableTweak = ServiceDisableTweak {
    meta: Meta {
        id: "privacy.telemetry.diagtrack",
        risk: RiskLevel::Moderate,
        anticheat_safe: true,
        requirements: Requirements::NONE,
        needs_reboot: false,
    },
    service: "DiagTrack",
};

const fn advanced_service(id: &'static str, service: &'static str) -> ServiceDisableTweak {
    ServiceDisableTweak {
        meta: Meta { id, risk: RiskLevel::Advanced, anticheat_safe: false, requirements: Requirements::NONE, needs_reboot: false },
        service,
    }
}

/// SysMain (antes Superfetch): precarga en RAM lo que más se usa.
pub const SYSMAIN: ServiceDisableTweak = advanced_service("services.memory.disable_sysmain", "SysMain");

/// Indexador de Windows Search.
pub const SEARCH_INDEXER: ServiceDisableTweak = advanced_service("services.search.disable_indexer", "WSearch");

/// Servicios de diagnóstico que solo alimentan la telemetría y las herramientas de
/// depuración de Windows (ejecución de diagnósticos, recolector del hub de
/// diagnóstico y publicación de datos). `Moderate`: el perfilador de Visual Studio
/// usa el recolector del hub de diagnóstico.
pub const DIAGNOSTICS: ServicesDisableTweak = ServicesDisableTweak {
    meta: Meta {
        id: "services.diagnostics.disable",
        risk: RiskLevel::Moderate,
        anticheat_safe: true,
        requirements: Requirements::NONE,
        needs_reboot: false,
    },
    services: &["diagsvc", "diagnosticshub.standardcollector.service", "dcpsvc"],
};

/// Servicios que casi nadie usa: mapas sin conexión, modo de tienda y el
/// enrutado de mensajes WAP (telemetría y MDM). `Moderate`: un equipo gestionado
/// por MDM usa `dmwappushservice`.
pub const LEGACY: ServicesDisableTweak = ServicesDisableTweak {
    meta: Meta {
        id: "services.legacy.disable",
        risk: RiskLevel::Moderate,
        anticheat_safe: true,
        requirements: Requirements::NONE,
        needs_reboot: false,
    },
    services: &["MapsBroker", "RetailDemo", "dmwappushservice"],
};

/// Informe de errores de Windows: solo envía volcados a Microsoft; los registros locales siguen.
pub const ERROR_REPORTING: ServicesDisableTweak = ServicesDisableTweak {
    meta: Meta {
        id: "services.error_reporting.disable",
        risk: RiskLevel::Moderate,
        anticheat_safe: true,
        requirements: Requirements::NONE,
        needs_reboot: false,
    },
    services: &["WerSvc"],
};
