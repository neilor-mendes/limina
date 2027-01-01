// SPDX-License-Identifier: GPL-2.0-only WITH LicenseRef-limina-exception
// Copyright © 2026 Gustavo Noronha Silva

//! What the Network section shows: one row per network card, and the edits waiting for Save.
//!
//! Like `drives`, everything here is decided without AppKit, so it is tested as it is;
//! `disks_view` draws it with the rows the drives have.
//!
//! The first card is not like the others: it has the SSH forward, and it is turned off rather
//! than removed, which keeps it in `vm.toml` and turns the others off with it
//! ([`crate::vmlib::schema::VmConfig::network_off`]).

use super::drives::{Missing, Picture, Tone};
use super::settings::{MoreNic, NicChoice, nic_choices, nic_index};
use crate::uplinks::Uplink;
use crate::vmlib::schema::{MAX_NETWORKS, NetworkEntry, VmConfig};

/// What a row's button does; the number is the card's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Change(usize),
    Remove(usize),
    Keep(usize),
    TurnOff,
    TurnOn,
}

impl Act {
    pub fn title(self) -> &'static str {
        match self {
            Act::Change(_) => "Change",
            Act::Remove(_) => "Remove",
            Act::Keep(_) => "Keep",
            Act::TurnOff => "Turn Off",
            Act::TurnOn => "Turn On",
        }
    }

    pub fn place(self) -> usize {
        match self {
            Act::Change(i) | Act::Remove(i) | Act::Keep(i) => i,
            Act::TurnOff | Act::TurnOn => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub picture: Picture,
    pub name: String,
    pub note: Option<(String, Tone)>,
    pub detail: String,
    pub acts: Vec<Act>,
}

#[derive(Debug, Clone, PartialEq)]
struct Card {
    /// Its MAC and what it was when the window opened; `None` for one Save adds.
    was: Option<(String, NicChoice)>,
    choice: NicChoice,
    /// Save removes it.
    gone: bool,
}

/// The VM's network cards as the window holds them, the first one first.
#[derive(Debug, Clone, Default)]
pub struct Nics {
    cards: Vec<Card>,
    off: bool,
    was_off: bool,
    /// The first card's SSH port, as typed.
    port: String,
    was_port: String,
    uplinks: Vec<Uplink>,
}

fn choice_of(entry: &NetworkEntry, uplinks: &[Uplink]) -> NicChoice {
    let choices = nic_choices(Some(entry), uplinks);
    let at = nic_index(Some(entry), &choices) as usize;
    choices.get(at).cloned().unwrap_or(NicChoice::Nat)
}

/// What `choice` does for a card, in its sheet; `first`: for the one with the SSH port.
pub fn about(choice: &NicChoice, first: bool) -> String {
    if *choice == NicChoice::Nat && !first {
        return "Shares this Mac's connection. Network card 1 is the one with an SSH port, and with \
                Limina's own NAT to move to when a VPN takes macOS's."
            .into();
    }
    let tip = choice.tip();
    let mut chars = tip.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// Whether `text` is an SSH port: a number up to 65535, 0 for automatic.
pub fn is_port(text: &str) -> bool {
    text.trim().parse::<u16>().is_ok()
}

impl Nics {
    pub fn of(cfg: &VmConfig, uplinks: Vec<Uplink>) -> Self {
        let port = cfg
            .network_off
            .as_ref()
            .or(cfg.networks.first())
            .map_or(0, |n| n.ssh_port)
            .to_string();
        let cards = cfg
            .network_off
            .iter()
            .chain(&cfg.networks)
            .map(|n| {
                let choice = choice_of(n, &uplinks);
                Card {
                    was: Some((n.mac.clone(), choice.clone())),
                    choice,
                    gone: false,
                }
            })
            .collect();
        let off = cfg.network_off.is_some();
        Nics {
            cards,
            off,
            was_off: off,
            was_port: port.clone(),
            port,
            uplinks,
        }
    }

    /// Back to the cards the VM has, as a suspended one keeps them. The SSH port is not part of
    /// its session, so what was typed stays.
    pub fn as_saved(&mut self, cfg: &VmConfig) {
        let port = std::mem::take(&mut self.port);
        *self = Nics::of(cfg, std::mem::take(&mut self.uplinks));
        self.port = port;
    }

    /// The first card, as the form has it: [`NicChoice::None`] when there is none or it is off.
    pub fn first(&self) -> NicChoice {
        match self.cards.first() {
            Some(card) if !self.off => card.choice.clone(),
            _ => NicChoice::None,
        }
    }

    pub fn port(&self) -> &str {
        &self.port
    }

    /// The cards after the first, as the form has them.
    pub fn more(&self) -> Vec<MoreNic> {
        self.cards
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, c)| !c.gone)
            .map(|(i, c)| MoreNic {
                from: c.was.as_ref().map(|_| i - 1),
                choice: c.choice.clone(),
            })
            .collect()
    }

    /// Why no card can be added now; `None` when one can.
    pub fn full(&self) -> Option<&'static str> {
        if self.off && !self.cards.is_empty() {
            Some("The network is off. Turn it on to add to it.")
        } else if self.cards.iter().filter(|c| !c.gone).count() >= MAX_NETWORKS {
            Some("This machine has as many network cards as it can have.")
        } else {
            None
        }
    }

    pub fn add(&mut self, choice: NicChoice) {
        if self.cards.is_empty() {
            self.off = false;
        }
        self.cards.push(Card {
            was: None,
            choice,
            gone: false,
        });
    }

    /// Remove a card, or bring back one that was to go. One Save would add is just dropped.
    pub fn remove(&mut self, i: usize) {
        match self.cards.get_mut(i) {
            Some(card) if card.was.is_some() => card.gone = !card.gone,
            Some(_) => drop(self.cards.remove(i)),
            None => {}
        }
    }

    /// Turn the network off, or back on.
    pub fn turn_over(&mut self) {
        self.off = !self.off;
    }

    pub fn change(&mut self, i: usize, choice: NicChoice, port: Option<String>) {
        if let Some(card) = self.cards.get_mut(i) {
            card.choice = choice;
        }
        if let Some(port) = port {
            self.port = port.trim().to_string();
        }
    }

    /// The networks card `i` can be on, or a new one (`None`), and which it is on now.
    pub fn choices(&self, i: Option<usize>) -> (Vec<NicChoice>, usize) {
        let card = i.and_then(|i| self.cards.get(i));
        let mut all = nic_choices(None, &self.uplinks);
        all.retain(|c| *c != NicChoice::None);
        // What it was and what it is stay on offer, an unplugged adapter too.
        let was = card.and_then(|c| c.was.as_ref()).map(|(_, c)| c);
        for choice in was.into_iter().chain(card.map(|c| &c.choice)) {
            if !all.contains(choice) {
                all.push(choice.clone());
            }
        }
        let at = card.and_then(|c| all.iter().position(|a| *a == c.choice));
        (all, at.unwrap_or(0))
    }

    /// The interfaces a card can be bridged onto now.
    pub fn bridges(&self) -> Vec<NicChoice> {
        let mut all = nic_choices(None, &self.uplinks);
        all.retain(|c| matches!(c, NicChoice::Bridged { .. }));
        all
    }

    /// The rows. `open`: the cards can be changed now; `port_open`: the SSH port can, which is
    /// so for a suspended VM as well.
    pub fn rows(&self, open: bool, port_open: bool) -> Vec<Row> {
        self.cards
            .iter()
            .enumerate()
            .map(|(i, card)| self.row(i, card, open, port_open))
            .collect()
    }

    fn row(&self, i: usize, card: &Card, open: bool, port_open: bool) -> Row {
        let there = match &card.choice {
            NicChoice::Bridged { ifname, .. } => self.uplinks.iter().any(|u| u.ifname == *ifname),
            NicChoice::BridgedUnset => false,
            _ => true,
        };
        let (picture, name, on) = match &card.choice {
            NicChoice::Bridged { ifname, .. } => {
                let on = self.uplinks.iter().find(|u| u.ifname == *ifname);
                let picture = match there {
                    true => Picture::Bridged,
                    false => Picture::Missing(Missing::Nic),
                };
                let on = on.map_or_else(|| ifname.clone(), Uplink::label);
                (picture, "Bridged", Some(on))
            }
            NicChoice::BridgedUnset => (Picture::Missing(Missing::Nic), "Bridged", None),
            _ => (Picture::Nat, "NAT", None),
        };
        let forwards = i == 0 && card.choice == NicChoice::Nat;
        let changed = card
            .was
            .as_ref()
            .is_some_and(|(_, was)| *was != card.choice)
            || (forwards && self.port != self.was_port);
        let pending = |words: &str| Some((words.to_string(), Tone::Pending));
        let note = if card.gone {
            pending("Removed when you save")
        } else if card.was.is_none() {
            pending("Added when you save")
        } else if self.off && !self.was_off {
            pending("Turns off when you save")
        } else if self.off {
            Some(("Off".to_string(), Tone::Quiet))
        } else if card.choice == NicChoice::BridgedUnset {
            Some(("No interface chosen".to_string(), Tone::Bad))
        } else if !there {
            Some(("Not available now".to_string(), Tone::Bad))
        } else if self.was_off {
            pending("Turns on when you save")
        } else if changed {
            pending("Changes when you save")
        } else {
            None
        };
        let mut detail: Vec<String> = on.into_iter().collect();
        if forwards {
            detail.push(match self.port.trim() {
                "0" => "SSH port auto".to_string(),
                port => format!("SSH port {port}"),
            });
        }
        detail.push(match &card.was {
            Some((mac, _)) => format!("MAC {mac}"),
            None => "New MAC address".to_string(),
        });
        let acts = match (open, i) {
            (false, _) if port_open && forwards && !self.off => vec![Act::Change(i)],
            (false, _) => Vec::new(),
            (true, 0) if self.off => vec![Act::TurnOn],
            (true, 0) if card.was.is_some() => vec![Act::Change(0), Act::TurnOff],
            (true, _) if card.gone => vec![Act::Keep(i)],
            (true, _) if self.off => Vec::new(),
            (true, _) => vec![Act::Change(i), Act::Remove(i)],
        };
        Row {
            picture,
            name: name.to_string(),
            note,
            detail: detail.join(" · "),
            acts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vmlib::schema::NetMode;

    fn uplinks() -> Vec<Uplink> {
        vec![Uplink {
            ifname: "en0".into(),
            kind: Some("Wi-Fi".into()),
        }]
    }

    fn entry(mode: NetMode, uplink: Option<&str>, mac: &str) -> NetworkEntry {
        NetworkEntry {
            mode,
            mac: mac.into(),
            ssh_port: 0,
            uplink: uplink.map(str::to_string),
        }
    }

    fn cfg(networks: Vec<NetworkEntry>) -> VmConfig {
        let mut cfg: VmConfig = toml::from_str(
            "config_version = 1\n[identity]\nname = \"n\"\nuuid = \"u\"\ncreated = \"2027-01-01T00:00:00Z\"\n[hardware]\n",
        )
        .unwrap();
        cfg.networks = networks;
        cfg
    }

    fn two() -> VmConfig {
        cfg(vec![
            entry(NetMode::Nat, None, "02::1"),
            entry(NetMode::Bridged, Some("en0"), "02::2"),
        ])
    }

    fn notes(n: &Nics) -> Vec<Option<String>> {
        let rows = n.rows(true, true);
        rows.into_iter().map(|r| r.note.map(|n| n.0)).collect()
    }

    fn wifi() -> NicChoice {
        nic_choices(None, &uplinks())[2].clone()
    }

    #[test]
    fn a_row_says_what_each_card_is_and_what_can_be_done_with_it() {
        let n = Nics::of(&two(), uplinks());
        let rows = n.rows(true, true);
        assert_eq!(rows[0].name, "NAT");
        assert_eq!(rows[0].detail, "SSH port auto · MAC 02::1");
        assert_eq!(rows[0].acts, [Act::Change(0), Act::TurnOff]);
        assert_eq!(rows[1].name, "Bridged");
        assert_eq!(rows[1].detail, "Wi-Fi (en0) · MAC 02::2");
        assert_eq!(rows[1].acts, [Act::Change(1), Act::Remove(1)]);
        assert_eq!(notes(&n), [None, None]);
        // Running: nothing. Suspended: the SSH port alone.
        assert!(n.rows(false, false).iter().all(|r| r.acts.is_empty()));
        let suspended = n.rows(false, true);
        assert_eq!(suspended[0].acts, [Act::Change(0)]);
        assert!(suspended[1].acts.is_empty());
    }

    #[test]
    fn only_the_first_card_is_said_to_have_the_ssh_port() {
        assert!(
            about(&NicChoice::Nat, true).starts_with("Shares this Mac's connection; you reach")
        );
        assert!(about(&NicChoice::Nat, false).contains("Network card 1 is the one"));
        assert_eq!(about(&wifi(), true), about(&wifi(), false));
    }

    #[test]
    fn what_save_would_do_is_said_beside_each_card() {
        let mut n = Nics::of(&two(), uplinks());
        n.remove(1);
        n.add(NicChoice::Nat);
        n.change(0, NicChoice::Nat, Some(" 2300 ".into()));
        let said = |s: &str| Some(s.to_string());
        assert_eq!(
            notes(&n),
            [
                said("Changes when you save"),
                said("Removed when you save"),
                said("Added when you save")
            ]
        );
        assert_eq!(n.port(), "2300");
        assert_eq!(n.more().len(), 1);
        assert_eq!(n.more()[0].from, None);
        // Kept, and the new one dropped: as it was but for the port.
        n.remove(1);
        n.remove(2);
        assert_eq!(notes(&n), [said("Changes when you save"), None]);
    }

    #[test]
    fn the_first_card_turns_the_others_off_with_it_and_back_on() {
        let mut n = Nics::of(&two(), uplinks());
        n.turn_over();
        assert_eq!(n.first(), NicChoice::None);
        assert_eq!(n.more().len(), 1, "the other stays in vm.toml");
        assert!(
            notes(&n)
                .iter()
                .all(|s| s.as_deref() == Some("Turns off when you save"))
        );
        assert!(n.full().is_some());

        let mut off = two();
        off.network_off = Some(off.networks.remove(0));
        let mut n = Nics::of(&off, uplinks());
        let rows = n.rows(true, true);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].acts, [Act::TurnOn]);
        assert!(
            rows.iter()
                .all(|r| r.note == Some(("Off".into(), Tone::Quiet)))
        );
        n.turn_over();
        assert_eq!(n.first(), NicChoice::Nat);
        assert_eq!(n.more()[0].from, Some(0));
    }

    #[test]
    fn a_machine_with_no_card_gets_a_first_one() {
        let mut n = Nics::of(&cfg(Vec::new()), uplinks());
        assert!(n.rows(true, true).is_empty());
        assert_eq!(n.full(), None);
        n.add(wifi());
        n.add(NicChoice::Nat);
        assert_eq!(n.first(), wifi());
        // Dropped again, the next one is the first.
        n.remove(0);
        assert_eq!(n.first(), NicChoice::Nat);
        assert_eq!(
            n.rows(true, true)[0].detail,
            "SSH port auto · New MAC address"
        );
        assert!(n.more().is_empty());
        for _ in 1..MAX_NETWORKS {
            n.add(NicChoice::Nat);
        }
        assert!(n.full().is_some());
    }

    #[test]
    fn an_interface_that_is_not_there_is_said_and_stays_on_offer() {
        let mut n = Nics::of(
            &cfg(vec![
                entry(NetMode::Bridged, Some("en7"), "02::1"),
                entry(NetMode::Bridged, None, "02::2"),
            ]),
            uplinks(),
        );
        let rows = n.rows(true, true);
        assert_eq!(rows[0].detail, "en7 · MAC 02::1");
        assert_eq!(rows[0].note, Some(("Not available now".into(), Tone::Bad)));
        assert_eq!(
            rows[1].note,
            Some(("No interface chosen".into(), Tone::Bad))
        );
        n.change(0, NicChoice::Nat, None);
        let (all, at) = n.choices(Some(0));
        assert_eq!((all.len(), at), (3, 0), "{all:?}");
        assert_eq!(n.choices(None).0.len(), 2);
        assert_eq!(n.bridges(), [wifi()]);
    }

    #[test]
    fn a_suspended_machine_keeps_its_cards_and_the_port_typed() {
        let cfg = two();
        let mut n = Nics::of(&cfg, uplinks());
        n.add(NicChoice::Nat);
        n.change(0, wifi(), Some("2300".into()));
        n.as_saved(&cfg);
        assert_eq!(n.first(), NicChoice::Nat);
        assert_eq!((n.more().len(), n.port()), (1, "2300"));
    }
}
