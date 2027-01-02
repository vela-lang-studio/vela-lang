#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::{fs, path::Path, process::Command};

#[path = "support/adapter.rs"]
mod adapter;
#[path = "support/axioms.rs"]
mod axioms;
#[path = "support/child.rs"]
mod child;

fn replay(dir: &Path, label: &str, mut proof: String, extra: &str, names: &[&str]) {
    let image = adapter::success(
        Command::new("scripts/bootstrap-link-adapter.py")
            .arg(label)
            .arg(dir),
    );
    proof.push_str(include_str!("../proof/PrivateABI.lean"));
    proof.push_str(include_str!("../proof/LinkAdapter.lean"));
    proof.push_str(std::str::from_utf8(&image).unwrap());
    proof.push_str(extra);
    proof.push_str(include_str!("support/link_adapter.lean"));
    fs::write(dir.join("Replay.lean"), proof).unwrap();
    axioms::check(
        child::output(
            Command::new("lean")
                .current_dir(dir)
                .args(["-DwarningAsError=true", "Replay.lean"]),
        ),
        names,
    );
}

#[test]
fn linker_calls_preserve_the_frame_and_report_the_certified_end_address_or_trap() {
    let work = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = work.path();
    let policy = include_str!("../bootstrap/linker/region.xeno");
    let spec = include_str!("../proof/LinkRegion.lean");
    let region = xeno::certify(&format!("pub extern \"C\" {policy}"), Some(spec)).unwrap();
    fs::write(dir.join("region.o"), &region.object).unwrap();
    let policy = include_str!("../bootstrap/linker/elf64/address.xeno");
    let spec = include_str!("../proof/LinkAddress.lean");
    let address = xeno::certify(&format!("pub extern \"C\" {policy}"), Some(spec)).unwrap();
    fs::write(dir.join("address.o"), &address.object).unwrap();
    adapter::build_caller(dir, "linker");
    replay(
        dir,
        "region",
        region.lean + include_str!("../proof/LinkRegionSpec.lean"),
        include_str!("../proof/RegionAdapterSpec.lean"),
        &[
            "Xeno.object_correct",
            "Xeno.regionResult",
            "Xeno.ABI.arguments3",
            "Xeno.LinkCall.stackLimit",
            "Xeno.LinkCall.adapterCorrect",
            "Xeno.LinkCall.siteCorrect",
            "Xeno.LinkCall.linkedFits",
            "Xeno.LinkCall.linkedRegion",
        ],
    );
    replay(
        dir,
        "address",
        address.lean + include_str!("../proof/LinkAddressSpec.lean"),
        include_str!("../proof/AddressAdapterSpec.lean"),
        &[
            "Xeno.object_correct",
            "Xeno.addressResult",
            "Xeno.bssSymbol",
            "Xeno.ABI.arguments2",
            "Xeno.LinkCall.stackLimit",
            "Xeno.LinkCall.adapterCorrect",
            "Xeno.LinkCall.siteCorrect",
            "Xeno.LinkCall.linkedFits",
            "Xeno.LinkCall.linkedAddress",
            "Xeno.LinkCall.linkedBss",
        ],
    );
}
