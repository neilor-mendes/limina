// SPDX-License-Identifier: GPL-2.0-only WITH LicenseRef-limina-exception
// Copyright © 2026 Gustavo Noronha Silva

//! The logo of the Linux a machine runs, before its name.
//!
//! The files and where they are from: `assets/distros/NOTICE.txt`. Each is one shape, drawn in the
//! distribution's colour, lighter in a dark window where it needs to be, or in the text's where that
//! colour would be lost.

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor, NSImage, NSImageScaling,
    NSImageView,
};
use objc2_foundation::{NSArray, NSData, NSSize, NSString};

struct Logo {
    svg: &'static [u8],
    /// 0xRRGGBB in a light window and in a dark one; `None` for the text's.
    colour: Option<(u32, u32)>,
}

macro_rules! logo {
    ($file:literal, $colour:expr) => {
        Logo {
            svg: include_bytes!(concat!("../../../../assets/distros/", $file, ".svg")),
            colour: $colour,
        }
    };
}

/// By the names [`crate::guest_system`] gives.
const LOGOS: &[(&str, Logo)] = &[
    ("Debian", logo!("debian", Some((0xa81d33, 0xbf5868)))),
    ("Ubuntu", logo!("ubuntu", Some((0xe95420, 0xe95420)))),
    (
        "Fedora Asahi Remix",
        logo!("asahilinux", Some((0xa61200, 0xc1594c))),
    ),
    ("Fedora", logo!("fedora", Some((0x51a2da, 0x51a2da)))),
    ("RHEL", logo!("redhat", Some((0xee0000, 0xf01717)))),
    ("CentOS Stream", logo!("centos", None)),
    ("CentOS", logo!("centos", None)),
    (
        "Rocky Linux",
        logo!("rockylinux", Some((0x10b981, 0x10b981))),
    ),
    ("AlmaLinux", logo!("almalinux", None)),
    ("SLES", logo!("suse", None)),
    (
        "openSUSE Leap",
        logo!("opensuse", Some((0x73ba25, 0x73ba25))),
    ),
    (
        "openSUSE Tumbleweed",
        logo!("opensuse", Some((0x73ba25, 0x73ba25))),
    ),
    ("Arch Linux", logo!("archlinux", Some((0x1793d1, 0x1793d1)))),
    ("Manjaro", logo!("manjaro", Some((0x35bfa4, 0x35bfa4)))),
    (
        "EndeavourOS",
        logo!("endeavouros", Some((0x7f7fff, 0x7f7fff))),
    ),
    (
        "Alpine Linux",
        logo!("alpinelinux", Some((0x0d597f, 0x47819e))),
    ),
    ("Kali Linux", logo!("kalilinux", Some((0x557c94, 0x587f96)))),
    ("Devuan", logo!("devuan", None)),
    ("Raspbian", logo!("raspberrypi", Some((0xa22846, 0xb85c72)))),
    ("Linux Mint", logo!("linuxmint", Some((0x86be43, 0x86be43)))),
    ("Pop!_OS", logo!("popos", Some((0x48b9c7, 0x48b9c7)))),
    ("Zorin OS", logo!("zorin", Some((0x15a6f0, 0x15a6f0)))),
    (
        "elementary OS",
        logo!("elementary", Some((0x64baff, 0x64baff))),
    ),
    ("NixOS", logo!("nixos", Some((0x5277c3, 0x5478c4)))),
    ("Gentoo", logo!("gentoo", Some((0x54487a, 0x7d749a)))),
    ("Void Linux", logo!("voidlinux", Some((0x478061, 0x4d8466)))),
];

/// Any other Linux.
const TUX: Logo = logo!("linux", None);

/// The logo for a system named as "Debian 13".
fn logo(system: &str) -> &'static Logo {
    LOGOS
        .iter()
        .find(|(name, _)| {
            system
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        .map_or(&TUX, |(_, logo)| logo)
}

fn image(logo: &Logo, size: f64) -> Option<Retained<NSImage>> {
    let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(logo.svg))?;
    image.setSize(NSSize::new(size, size));
    image.setTemplate(true);
    Some(image)
}

fn rgb(rgb: u32) -> Retained<NSColor> {
    let part = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), 1.0)
}

/// One colour in a light window and the other in a dark one, also when that changes.
fn by_appearance(light: u32, dark: u32) -> Retained<NSColor> {
    let (light, dark) = (rgb(light), rgb(dark));
    let pick = RcBlock::new(move |on: NonNull<NSAppearance>| {
        // SAFETY: AppKit passes a live appearance; the names are its constants.
        let (on, names) = unsafe {
            (
                on.as_ref(),
                [NSAppearanceNameAqua, NSAppearanceNameDarkAqua],
            )
        };
        let best = on.bestMatchFromAppearancesWithNames(&NSArray::from_slice(&names));
        let is_dark = best.is_some_and(|name| &*name == names[1]);
        NonNull::from(if is_dark { &*dark } else { &*light })
    });
    // SAFETY: the block returns a colour it keeps alive.
    unsafe { NSColor::colorWithName_dynamicProvider(None, &pick) }
}

/// The logo of what a machine runs, `size` points square; a plain display while it is not known.
pub fn view(mtm: MainThreadMarker, system: Option<&str>, size: f64) -> Retained<NSImageView> {
    let known = system.map(logo);
    let image = match known {
        Some(logo) => image(logo, size),
        None => super::view::symbol("display", size * 0.8),
    };
    let view = match image {
        Some(image) => NSImageView::imageViewWithImage(&image, mtm),
        None => NSImageView::new(mtm),
    };
    view.setImageScaling(NSImageScaling::ScaleProportionallyDown);
    let tint = match known.map(|l| l.colour) {
        Some(Some((light, dark))) => by_appearance(light, dark),
        Some(None) => NSColor::labelColor(),
        None => NSColor::secondaryLabelColor(),
    };
    view.setContentTintColor(Some(&tint));
    view.setToolTip(system.map(NSString::from_str).as_deref());
    view.widthAnchor()
        .constraintEqualToConstant(size)
        .setActive(true);
    view.heightAnchor()
        .constraintEqualToConstant(size)
        .setActive(true);
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_distribution_known_by_name_has_its_logo_but_these() {
        let without: Vec<&str> = crate::guest_system::known_names()
            .filter(|name| std::ptr::eq(logo(name), &TUX) || logo(name).svg == TUX.svg)
            .collect();
        assert_eq!(without, ["Oracle Linux", "Amazon Linux"]);
    }

    #[test]
    fn the_logo_is_by_the_whole_name() {
        let svg = |system| logo(system).svg;
        assert_eq!(svg("Debian 13"), svg("Debian"));
        assert_ne!(svg("Fedora Asahi Remix 44"), svg("Fedora 45"));
        assert_eq!(svg("Debianish 1"), TUX.svg);
        assert_eq!(svg(""), TUX.svg);
    }

    /// macOS draws an arc wrong when its flags are run together ("0 01-.99"), as SVG allows and
    /// the files were published: Debian's swirl came out as another shape.
    #[test]
    fn every_arc_is_written_with_its_seven_numbers_apart() {
        for (name, logo) in LOGOS.iter().chain([&("Linux", TUX)]) {
            let svg = std::str::from_utf8(logo.svg).unwrap();
            let path = svg
                .split(" d=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            for arc in path.split(['a', 'A']).skip(1) {
                let end = arc.find(|c: char| c.is_ascii_alphabetic());
                let numbers = arc[..end.unwrap_or(arc.len())].split(' ');
                assert_eq!(numbers.count(), 7, "{name}: {arc}");
            }
        }
    }

    #[test]
    fn every_logo_is_a_picture_macos_reads() {
        for (name, logo) in LOGOS {
            let image = image(logo, 16.0).unwrap_or_else(|| panic!("{name}"));
            assert!(image.isValid(), "{name}");
        }
        assert!(image(&TUX, 16.0).is_some());
    }
}
