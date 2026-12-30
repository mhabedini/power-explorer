//! Signs that the laptop still belongs to somebody else, or can be locked remotely.
//! For a used laptop these matter more than any hardware fault: they cannot be repaired.

use super::wmi::{RowExt, Wmi};
use crate::model::{Findings, Outcome};
use crate::win::{reg_string, reg_subkeys, reg_u64};
use serde::Serialize;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Ownership {
    pub domain: Option<String>,
    /// Joined to a company's Microsoft Entra directory.
    pub entra: Option<String>,
    /// Managed remotely through this address.
    pub mdm: Option<String>,
    pub autopilot: Option<String>,
    pub antitheft: bool,
    pub serial_missing: bool,
    pub activated: Option<bool>,
    pub tpm: Option<String>,
    pub secure_boot: Option<bool>,
}

pub fn read() -> Ownership {
    let mut o = Ownership {
        entra: entra(),
        mdm: mdm(),
        autopilot: autopilot(),
        antitheft: antitheft(),
        secure_boot: reg_u64(
            r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
            "UEFISecureBootEnabled",
        )
        .map(|v| v == 1),
        ..Default::default()
    };
    if let Some(w) = Wmi::cimv2() {
        let pc = w.first("SELECT PartOfDomain, Domain FROM Win32_ComputerSystem");
        o.domain = pc.flag("PartOfDomain").then(|| pc.text("Domain"));
        let serial = w.first("SELECT SerialNumber FROM Win32_BIOS").text("SerialNumber");
        o.serial_missing = is_placeholder(&serial);
        o.tpm = w
            .query("SELECT Name FROM Win32_PnPEntity WHERE PNPClass = 'SecurityDevices'")
            .iter()
            .map(|r| r.text("Name"))
            .find(|n| n.contains("Trusted Platform"));
        // The application id is Windows itself, which leaves Office licences out.
        let licences = w.query(
            "SELECT LicenseStatus FROM SoftwareLicensingProduct \
             WHERE ApplicationID = '55c92734-d682-4d71-983e-d6ec3f16059f' \
             AND PartialProductKey IS NOT NULL",
        );
        o.activated = (!licences.is_empty())
            .then(|| licences.iter().any(|l| l.num("LicenseStatus") == Some(1)));
    }
    o
}

fn entra() -> Option<String> {
    const JOIN: &str = r"SYSTEM\CurrentControlSet\Control\CloudDomainJoin\JoinInfo";
    let key = reg_subkeys(JOIN).into_iter().next()?;
    let tenant = reg_string(&format!(r"{JOIN}\{key}"), "UserEmail")
        .and_then(|mail| mail.split('@').nth(1).map(str::to_owned));
    Some(tenant.unwrap_or_else(|| "unknown organisation".into()))
}

fn mdm() -> Option<String> {
    const ENROLLMENTS: &str = r"SOFTWARE\Microsoft\Enrollments";
    reg_subkeys(ENROLLMENTS).iter().find_map(|key| {
        let path = format!(r"{ENROLLMENTS}\{key}");
        // Home machines have enrolment keys too, but none with a discovery address.
        reg_string(&path, "DiscoveryServiceFullURL")
    })
}

fn autopilot() -> Option<String> {
    const KEY: &str = r"SOFTWARE\Microsoft\Provisioning\Diagnostics\Autopilot";
    ["CloudAssignedTenantDomain", "CloudAssignedTenantId", "TenantId"]
        .iter()
        .find_map(|name| reg_string(KEY, name))
        .filter(|v| !v.starts_with("00000000-"))
}

/// Absolute (Computrace) lives in the BIOS and reinstalls itself after a wipe.
fn antitheft() -> bool {
    ["rpcnet", "rpcnetp"].iter().any(|service| {
        reg_string(&format!(r"SYSTEM\CurrentControlSet\Services\{service}"), "ImagePath").is_some()
            || reg_u64(&format!(r"SYSTEM\CurrentControlSet\Services\{service}"), "Type").is_some()
    })
}

fn is_placeholder(serial: &str) -> bool {
    let s = serial.trim().to_ascii_lowercase();
    s.is_empty()
        || s.chars().all(|c| c == '0')
        || ["o.e.m", "default string", "system serial", "not applicable", "123456789", "none"]
            .iter()
            .any(|p| s.contains(p))
}

impl Ownership {
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let or_no = |v: &Option<String>| v.clone().unwrap_or_else(|| "No".into());
        let yes_no = |v: Option<bool>| match v {
            Some(true) => "Yes",
            Some(false) => "No",
            None => "Unknown",
        };
        vec![
            ("Company domain", or_no(&self.domain)),
            ("Company cloud account", or_no(&self.entra)),
            ("Remote management", or_no(&self.mdm)),
            ("Autopilot registration", or_no(&self.autopilot)),
            ("Anti-theft agent", if self.antitheft { "Absolute is running" } else { "None running" }.into()),
            ("Serial number", if self.serial_missing { "Missing or generic" } else { "Present" }.into()),
            ("Windows activated", yes_no(self.activated).into()),
            ("Security chip", self.tpm.clone().unwrap_or_else(|| "Not found".into())),
            ("Secure Boot", yes_no(self.secure_boot).into()),
        ]
    }

    pub fn outcome(&self) -> Outcome {
        let mut f = Findings::default();
        if let Some(who) = &self.autopilot {
            f.fail(format!(
                "Registered to a company through Autopilot ({who}). It will ask for their login after every reset."
            ));
        }
        if let Some(who) = &self.entra {
            f.fail(format!("Signed in to a company account ({who}). Ask for proof that it was released."));
        }
        if let Some(who) = &self.domain {
            f.fail(format!("Still joined to the company network {who}. Ask for proof of sale."));
        }
        if self.mdm.is_some() {
            f.fail("A company can control or wipe this computer remotely.");
        }
        if self.antitheft {
            f.fail("The Absolute anti-theft agent is running. The registered owner can lock this computer.");
        }
        if self.serial_missing {
            f.warn("The serial number is missing, which can mean a replaced motherboard.");
        }
        if self.activated == Some(false) {
            f.warn("Windows is not activated.");
        }
        if self.tpm.is_none() {
            f.warn("No security chip found, which Windows 11 needs. It may be turned off in the BIOS.");
        }
        let mut outcome = f.outcome("No company lock or remote management found in Windows.");
        for (k, v) in self.rows() {
            outcome = outcome.detail(k, v);
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Status;

    fn clean() -> Ownership {
        Ownership { activated: Some(true), tpm: Some("TPM 2.0".into()), ..Default::default() }
    }

    #[test]
    fn company_ties_fail() {
        assert_eq!(clean().outcome().status, Status::Pass);
        for tied in [
            Ownership { autopilot: Some("contoso.com".into()), ..clean() },
            Ownership { mdm: Some("https://mdm".into()), ..clean() },
            Ownership { antitheft: true, ..clean() },
        ] {
            assert_eq!(tied.outcome().status, Status::Fail);
        }
    }

    #[test]
    fn placeholder_serials() {
        assert!(is_placeholder("To be filled by O.E.M."));
        assert!(is_placeholder("System Serial Number"));
        assert!(is_placeholder("0000000"));
        assert!(!is_placeholder("PF2ABC12"));
    }
}
