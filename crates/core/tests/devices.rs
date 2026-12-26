//! Several devices that share one brain and exchange their changes in every possible order.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use mytopus_core::blobs::Blob;
use mytopus_core::body::{Author, Body};
use mytopus_core::ids::{DeviceId, ItemId, OpId};
use mytopus_core::keys::{SecretKey, VaultKey};
use mytopus_core::op::{Action, Heads, Kind, Op, Signed, SignedGenesis, recovery_proof};
use mytopus_core::store::{Incoming, Ingested, Store, StoreError};
use proptest::prelude::*;
use tempfile::TempDir;

struct Device {
    store: Store,
    _dir: TempDir,
}

struct World {
    recovery: SecretKey,
    devices: Vec<Device>,
}

fn clock() -> i64 {
    // Every device reads the same standing clock, which is the hardest case for ordering.
    1_800_000_000_000
}

impl World {
    fn new(count: usize) -> Self {
        let recovery = SecretKey::generate();
        let first = SecretKey::generate();
        let genesis = SignedGenesis::new(
            &first,
            "first",
            &recovery,
            VaultKey::generate().id(),
            clock(),
        );
        let mut world = Self {
            recovery,
            devices: Vec::new(),
        };
        world.join(first, &genesis);
        for i in 1..count {
            let key = SecretKey::generate();
            let public = key.public();
            world.devices[0].write(|w| {
                w.add(Action::DeviceAdd {
                    key: public,
                    name: format!("device {i}"),
                })
            });
            world.join(key, &genesis);
        }
        world.sync_all();
        world
    }

    fn join(&mut self, key: SecretKey, genesis: &SignedGenesis) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::create(dir.path(), key, genesis).unwrap();
        store.set_clock(clock);
        self.devices.push(Device { store, _dir: dir });
    }

    fn id(&self, device: usize) -> DeviceId {
        self.devices[device].store.me().clone()
    }

    /// Send everything one device knows to another.
    fn send(&mut self, from: usize, to: usize) -> Ingested {
        let incoming = self.devices[from].everything();
        self.devices[to].store.ingest(incoming).unwrap()
    }

    fn sync_all(&mut self) {
        for _ in 0..2 {
            for from in 0..self.devices.len() {
                for to in 0..self.devices.len() {
                    if from != to {
                        self.send(from, to);
                    }
                }
            }
        }
    }
}

impl Device {
    fn write<T>(
        &mut self,
        work: impl FnOnce(&mut mytopus_core::store::Writer) -> Result<T, StoreError>,
    ) -> T {
        self.store.write(work).unwrap()
    }

    fn everything(&self) -> Incoming {
        let ops: Vec<Signed> = self
            .store
            .heights()
            .keys()
            .flat_map(|dev| self.store.signed_after(dev, 0).to_vec())
            .collect();
        let mut blobs = HashMap::new();
        for entry in self.store.entries() {
            if let Action::Put { body, .. } = &entry.op.action
                && let Some(blob) = self.store.blobs().get(body).unwrap()
            {
                let content: Body = serde_json::from_slice(&blob.data).unwrap();
                for file in content.files.values() {
                    if let Some(file_blob) = self.store.blobs().get(&file.blob).unwrap() {
                        blobs.insert(file.blob.clone(), file_blob);
                    }
                }
                blobs.insert(body.clone(), blob);
            }
        }
        Incoming { ops, blobs }
    }

    fn put(&mut self, item: &ItemId, kind: Kind, text: &str, ok: bool) -> OpId {
        let body = Body {
            space: "personal".into(),
            name: "title".into(),
            text: text.into(),
            by: Author::person(),
            created: 1,
            ..Body::default()
        };
        let item = item.clone();
        self.write(|w| {
            let parents = w.store().state().items.get(&item).map(|i| i.tips());
            let body = w.add_body(&body)?;
            w.add(Action::Put {
                item,
                kind,
                parents: parents.unwrap_or_default(),
                body,
                ok,
                hold: false,
            })
        })
    }

    /// The last changes of somebody that are here.
    fn last(&self, signer: &DeviceId) -> Heads {
        self.store.heads().remove(signer).unwrap_or_default()
    }

    /// Remove somebody. Everything counts that is here from them.
    fn removal(&self, device: &DeviceId) -> Action {
        Action::DeviceRemove {
            device: device.clone(),
            last: self.last(device),
        }
    }

    /// A new recovery kit in place of all others.
    fn new_kit(&self, kit: &SecretKey) -> Action {
        let kits = self.store.state().membership.kits.keys();
        Action::RecoverySet {
            key: kit.public(),
            proof: recovery_proof(self.store.vault(), kit),
            old: kits.map(|kit| (kit.clone(), self.last(kit))).collect(),
        }
    }

    /// The devices that belong to the brain here.
    fn active(&self) -> BTreeSet<DeviceId> {
        let active = self.store.state().membership.active();
        active.map(|(id, _)| id.clone()).collect()
    }

    fn text(&self, item: &ItemId) -> Option<String> {
        let item = self.store.state().items.get(item)?;
        Some(item.current(&self.store)?.body.text.clone())
    }

    /// Everything a person or an agent can see, for comparing devices.
    fn view(&self) -> BTreeMap<String, String> {
        self.store
            .state()
            .items
            .iter()
            .map(|(id, item)| {
                let waiting: Vec<_> = item.waiting().iter().map(|v| v.op.clone()).collect();
                let shown = match item.current(&self.store) {
                    Some(c) => format!("{:?} {:?} {:?}", c.body, c.heads, c.conflict),
                    None => "nothing".to_owned(),
                };
                (id.to_string(), format!("{shown} waiting {waiting:?}"))
            })
            .collect()
    }
}

#[test]
fn an_edit_reaches_the_other_device_and_edits_of_different_lines_merge() {
    let mut world = World::new(2);
    let item = ItemId::random();
    world.devices[0].put(&item, Kind::Fact, "a\nb\nc\nd\ne\n", false);
    world.sync_all();
    assert_eq!(world.devices[1].text(&item).unwrap(), "a\nb\nc\nd\ne\n");
    world.devices[0].put(&item, Kind::Fact, "A\nb\nc\nd\ne\n", false);
    world.devices[1].put(&item, Kind::Fact, "a\nb\nc\nd\nE\n", false);
    world.sync_all();
    for device in &world.devices {
        assert_eq!(device.text(&item).unwrap(), "A\nb\nc\nd\nE\n");
        let item = &device.store.state().items[&item];
        assert!(item.current(&device.store).unwrap().conflict.is_empty());
        assert_eq!(item.tips().len(), 2);
    }
    // The next edit stands for both.
    world.devices[1].put(&item, Kind::Fact, "done", false);
    world.sync_all();
    assert_eq!(world.devices[0].text(&item).unwrap(), "done");
    assert_eq!(world.devices[0].store.state().items[&item].tips().len(), 1);
}

#[test]
fn an_edit_wins_over_a_deletion_at_the_same_time() {
    let mut world = World::new(2);
    let item = ItemId::random();
    world.devices[0].put(&item, Kind::Fact, "one", false);
    world.sync_all();
    let target = item.clone();
    world.devices[0].write(|w| {
        let parents = w.store().state().items[&target].tips();
        w.add(Action::Delete {
            item: target,
            kind: Kind::Fact,
            parents,
            by: Author::person(),
        })
    });
    assert_eq!(world.devices[0].text(&item), None);
    world.devices[1].put(&item, Kind::Fact, "two", false);
    world.sync_all();
    for device in &world.devices {
        assert_eq!(device.text(&item).as_deref(), Some("two"));
    }
}

#[test]
fn skills_wait_for_the_person_and_are_never_merged_by_the_program() {
    let mut world = World::new(2);
    let item = ItemId::random();
    let first = world.devices[0].put(&item, Kind::Skill, "v1", false);
    world.sync_all();
    for device in &world.devices {
        assert_eq!(device.text(&item), None);
        assert_eq!(device.store.state().items[&item].waiting().len(), 1);
    }
    let target = item.clone();
    world.devices[1].write(|w| {
        w.add(Action::Approve {
            item: target,
            op: first,
        })
    });
    world.sync_all();
    assert_eq!(world.devices[0].text(&item).as_deref(), Some("v1"));

    // A later proposal does not replace the approved version.
    let second = world.devices[0].put(&item, Kind::Skill, "evil", false);
    world.sync_all();
    assert_eq!(world.devices[1].text(&item).as_deref(), Some("v1"));
    let target = item.clone();
    world.devices[1].write(|w| {
        w.add(Action::Reject {
            item: target,
            op: second,
        })
    });
    world.sync_all();
    assert_eq!(world.devices[0].text(&item).as_deref(), Some("v1"));
    assert!(
        world.devices[0].store.state().items[&item]
            .waiting()
            .is_empty()
    );

    // Two approved versions at the same time: the person has to choose.
    world.devices[0].put(&item, Kind::Skill, "v2 a", true);
    world.devices[1].put(&item, Kind::Skill, "v2 b", true);
    world.sync_all();
    for device in &world.devices {
        let current = device.store.state().items[&item]
            .current(&device.store)
            .unwrap();
        assert_eq!(current.conflict.len(), 2);
    }
    assert_eq!(world.devices[0].view(), world.devices[1].view());
}

#[test]
fn a_fact_cannot_turn_into_a_skill() {
    let mut world = World::new(1);
    let item = ItemId::random();
    world.devices[0].put(&item, Kind::Fact, "harmless", false);
    world.devices[0].put(&item, Kind::Skill, "not approved", true);
    let state = world.devices[0].store.state();
    assert_eq!(state.items[&item].kind, Kind::Fact);
    assert_eq!(world.devices[0].text(&item).as_deref(), Some("harmless"));
}

#[test]
fn approvals_of_other_devices_can_be_ignored() {
    let mut world = World::new(2);
    let item = ItemId::random();
    let op = world.devices[0].put(&item, Kind::Instruction, "rule", true);
    world.sync_all();
    assert!(world.devices[1].text(&item).is_some());
    world.devices[1].store.set_strict(true);
    assert_eq!(world.devices[1].text(&item), None);
    let target = item.clone();
    world.devices[1].write(|w| w.add(Action::Approve { item: target, op }));
    assert_eq!(world.devices[1].text(&item).as_deref(), Some("rule"));
}

#[test]
fn forgetting_erases_everywhere_even_edits_that_arrive_later() {
    let mut world = World::new(3);
    let item = ItemId::random();
    world.devices[0].put(&item, Kind::Fact, "SECRET one", false);
    world.sync_all();
    // Device 2 is offline and edits the item at the same time.
    world.devices[2].put(&item, Kind::Fact, "SECRET two", false);
    let target = item.clone();
    world.devices[0].write(|w| {
        let blobs: BTreeSet<_> = w.store().state().items[&target]
            .versions
            .iter()
            .filter_map(|v| v.body.clone())
            .collect();
        w.add(Action::Forget {
            item: target,
            blobs,
        })
    });
    world.sync_all();
    for device in &world.devices {
        assert_eq!(device.text(&item), None);
        assert!(device.store.state().items[&item].waiting().is_empty());
        for file in all_files(device.store.dir()) {
            let text = std::fs::read(&file).unwrap();
            assert!(
                !String::from_utf8_lossy(&text).contains("SECRET"),
                "{file:?}"
            );
        }
        assert!(device.everything().blobs.is_empty());
    }
}

#[test]
fn a_removed_device_can_read_nothing_new_into_the_brain() {
    let mut world = World::new(3);
    let item = ItemId::random();
    world.devices[2].put(&item, Kind::Fact, "before", false);
    world.sync_all();
    let thief = world.id(2);
    let remove = world.devices[0].removal(&thief);
    // The thief goes on, also adds another device, before anybody notices.
    world.devices[2].put(&item, Kind::Fact, "after", false);
    let extra = SecretKey::generate();
    let public = extra.public();
    world.devices[2].write(|w| {
        w.add(Action::DeviceAdd {
            key: public,
            name: "extra".into(),
        })
    });
    // Device 1 sees that and edits something in the meantime, which must stay valid.
    world.send(2, 1);
    let other = ItemId::random();
    world.devices[1].put(&other, Kind::Fact, "honest", false);
    world.devices[0].write(|w| w.add(remove));
    world.sync_all();
    for device in &world.devices[..2] {
        assert_eq!(device.text(&item).as_deref(), Some("before"));
        assert_eq!(device.text(&other).as_deref(), Some("honest"));
        assert_eq!(device.active(), BTreeSet::from([world.id(0), world.id(1)]));
        // The person can see that there was another one, and who let it in.
        let membership = &device.store.state().membership;
        let extra = &membership.members[&extra.public().id()];
        assert_eq!((&extra.name[..], &extra.added.by), ("extra", &thief));
        assert_eq!((extra.out.len(), &extra.out[0].who), (1, &thief));
        assert!(membership.epochs.iter().all(|epoch| !epoch.is_clean));
    }
    // Its own program notices as well and refuses to go on.
    let result = world.devices[2]
        .store
        .write(|w| w.add(Action::Unknown).map(|_| ()));
    assert!(matches!(result, Err(StoreError::Removed)));
}

#[test]
fn a_key_is_clean_if_its_maker_knew_about_every_removal() {
    let mut world = World::new(4);
    let announce = |world: &mut World, device: usize| {
        let key = VaultKey::generate();
        let action = Action::Epoch {
            key: key.id().clone(),
            proof: key.proof(&world.id(device)),
        };
        world.devices[device].write(|w| w.add(action));
        key.id().clone()
    };
    let remove = |world: &mut World, device: usize, other: usize| {
        let removal = world.devices[device].removal(&world.id(other));
        world.devices[device].write(|w| w.add(removal));
    };
    let clean = |world: &World| {
        let epochs = |device: &Device| {
            let epochs = device.store.state().membership.epochs.clone();
            let clean = epochs.into_iter().filter(|epoch| epoch.is_clean);
            clean.map(|epoch| epoch.key).collect::<Vec<_>>()
        };
        let first = epochs(&world.devices[0]);
        assert_eq!(epochs(&world.devices[1]), first);
        first
    };
    let first = world.devices[0].store.genesis().key.clone();
    assert_eq!(clean(&world), [first]);

    remove(&mut world, 0, 3);
    let second = announce(&mut world, 0);
    // The other device makes a key as well, and has not heard of the removal yet.
    announce(&mut world, 1);
    world.sync_all();
    assert_eq!(clean(&world), [second]);

    // Both remove a device at the same time and make a key. Neither key is good for both.
    remove(&mut world, 0, 2);
    announce(&mut world, 0);
    let new = SecretKey::generate();
    let replace = world.devices[1].new_kit(&new);
    world.devices[1].write(|w| w.add(replace));
    announce(&mut world, 1);
    world.sync_all();
    assert_eq!(clean(&world), []);
    let last = announce(&mut world, 1);
    world.sync_all();
    assert_eq!(clean(&world), [last]);
}

#[test]
fn the_recovery_kit_decides_when_two_devices_remove_each_other() {
    let mut world = World::new(2);
    let (a, b) = (world.id(0), world.id(1));
    let remove_b = world.devices[0].removal(&b);
    let remove_a = world.devices[1].removal(&a);
    world.devices[1].write(|w| w.add(remove_a));
    let recovery = world.recovery.clone();
    world.devices[0].write(|w| w.add_as(&recovery, remove_b));
    world.sync_all();
    for device in &world.devices {
        assert_eq!(device.active(), BTreeSet::from([a.clone()]));
    }
}

#[test]
fn a_new_recovery_kit_replaces_the_old_one() {
    let mut world = World::new(2);
    let new = SecretKey::generate();
    let replace = world.devices[1].new_kit(&new);
    world.devices[1].write(|w| w.add(replace));
    world.sync_all();
    let old = world.recovery.clone();
    let remove = world.devices[0].removal(&world.id(1));
    let result = world.devices[0]
        .store
        .write(|w| w.add_as(&old, remove.clone()).map(|_| ()));
    assert!(matches!(result, Err(StoreError::WrongKey)));
    world.devices[0].write(|w| w.add_as(&new, remove));
    assert_eq!(world.devices[0].active(), BTreeSet::from([world.id(0)]));
}

#[test]
fn a_replaced_recovery_kit_can_do_nothing_more() {
    let mut world = World::new(3);
    let old = world.recovery.clone();
    let new = SecretKey::generate();
    let replace = world.devices[0].new_kit(&new);
    world.devices[0].write(|w| w.add(replace));
    // Somebody with the old kit acts as if they had not seen that. Device 2 is offline and does
    // not know about the new kit either, so it lets them in at first.
    let extra = SecretKey::generate();
    let add = Action::DeviceAdd {
        key: extra.public(),
        name: "extra".into(),
    };
    world.devices[2].write(|w| w.add_as(&old, add));
    let extra = extra.public().id();
    assert!(world.devices[2].active().contains(&extra));
    let is_in = |world: &World, i: usize| {
        let membership = &world.devices[i].store.state().membership;
        let kits: Vec<_> = membership.valid_kits().map(|(id, _)| id).collect();
        assert_eq!(kits, [&new.public().kit_id()]);
        assert!(!membership.is_contested(&extra));
        membership.belongs(&extra)
    };
    world.send(0, 1);
    world.send(2, 1);
    assert!(!is_in(&world, 1));
    world.send(0, 2);
    assert!(!is_in(&world, 2));
    world.sync_all();
    for i in 0..3 {
        assert!(!is_in(&world, i));
        let membership = &world.devices[i].store.state().membership;
        assert!(membership.is_out(&old.public().kit_id()));
        assert!(!membership.holders().contains_key(&old.public().id()));
    }
}

/// The thief pretends to have removed the honest computer long ago, before that one did anything.
/// So everybody whom it has added is in the quarrel as well. All computers see the same, also one
/// that gets everything at once.
#[test]
fn a_thief_who_strikes_back_causes_a_quarrel_and_the_kit_ends_it() {
    let mut world = World::new(3);
    let item = ItemId::random();
    world.devices[2].put(&item, Kind::Fact, "before", false);
    world.sync_all();
    let (honest, thief) = (world.id(0), world.id(2));
    let remove = world.devices[0].removal(&thief);
    world.devices[2].store.set_clock(|| 1);
    let lie = Action::DeviceRemove {
        device: honest.clone(),
        last: Heads::new(),
    };
    world.devices[2].write(|w| w.add(lie));
    world.devices[0].write(|w| w.add(remove.clone()));
    let new = SecretKey::generate();
    let add = Action::DeviceAdd {
        key: new.public(),
        name: "new".into(),
    };
    world.devices[0].write(|w| w.add(add));
    let genesis = world.devices[0].store.signed_genesis().clone();
    world.join(new, &genesis);
    let mut incoming = world.devices[2].everything();
    incoming.ops.extend(world.devices[0].everything().ops);
    let report = world.devices[3].store.ingest(incoming).unwrap();
    assert!(report.left.ops.is_empty() && report.refused == 0);
    world.sync_all();
    let kit = world.recovery.clone();
    for device in &mut world.devices {
        let membership = &device.store.state().membership;
        assert_eq!(membership.members.len(), 4);
        for id in membership.members.keys() {
            assert!(membership.is_contested(id) && !membership.belongs(id));
        }
        assert!(membership.belongs(&kit.public().kit_id()));
        assert!(membership.epochs.iter().all(|epoch| !epoch.is_clean));
        let result = device.store.write(|w| w.add(remove.clone()));
        assert!(matches!(result, Err(StoreError::Removed)));
    }

    // It works on every computer. Everything is back that honest computers did in the meantime.
    world.devices[1].write(|w| w.add_as(&kit, remove));
    world.sync_all();
    let honest = BTreeSet::from([honest, world.id(1), world.id(3)]);
    for device in &world.devices {
        assert_eq!(device.active(), honest);
        assert!(!device.store.state().membership.is_contested(&thief));
        assert_eq!(device.text(&item).as_deref(), Some("before"));
    }
}

#[test]
fn forged_and_changed_records_are_refused() {
    let mut world = World::new(2);
    let item = ItemId::random();
    world.devices[0].put(&item, Kind::Fact, "real", false);
    let good = world.devices[0].everything();

    let last = good
        .ops
        .iter()
        .position(|s| s.op.contains(item.as_str()))
        .unwrap();
    let change = |edit: &dyn Fn(&mut Signed)| {
        let mut ops = good.ops.clone();
        edit(&mut ops[last]);
        Incoming {
            ops,
            blobs: good.blobs.clone(),
        }
    };
    let bad = [
        change(&|s| s.op = s.op.replace("\"fact\"", "\"task\"")),
        change(&|s| s.sig = "0".repeat(128)),
        change(&|s| s.op = "{}".into()),
    ];
    for incoming in bad {
        let report = world.devices[1].store.ingest(incoming).unwrap();
        assert_eq!((report.added, report.refused), (0, 1));
        assert_eq!(world.devices[1].text(&item), None);
    }

    // Someone who is not part of the brain.
    let stranger = World::new(1);
    let report = world.devices[1]
        .store
        .ingest(stranger.devices[0].everything())
        .unwrap();
    assert_eq!(report.added, 0);

    // A content that does not fit its name is ignored, and can still arrive later.
    let mut swapped = world.devices[0].everything();
    for blob in swapped.blobs.values_mut() {
        blob.data.push(b' ');
    }
    let report = world.devices[1].store.ingest(swapped).unwrap();
    assert_eq!(report.added, 1);
    assert_eq!(world.devices[1].text(&item), None);
    world.send(0, 1);
    assert_eq!(world.devices[1].text(&item).as_deref(), Some("real"));
}

/// Everybody can write copies of real changes with another text or signature, and as many as they
/// like. They come together with the real ones, or before them.
#[test]
fn forged_copies_do_no_harm_to_the_real_changes() {
    let mut world = World::new(3);
    let mut items = Vec::new();
    for _ in 0..3 {
        let item = ItemId::random();
        world.devices[0].put(&item, Kind::Fact, "real", false);
        items.push(item);
    }
    let good = world.devices[0].everything();
    let mut forged = Vec::new();
    for signed in &good.ops {
        // Another text has another id. Some of them come before the real one, and some after it.
        forged.extend((1..6).map(|spaces| Signed {
            op: format!("{}{}", signed.op, " ".repeat(spaces)),
            sig: signed.sig.clone(),
        }));
        forged.push(Signed {
            op: signed.op.clone(),
            sig: "0".repeat(128),
        });
    }
    // One that would have to wait for others that will never come.
    let last = good.ops.iter().filter_map(|s| s.read().ok());
    let last = last
        .filter(|op| op.dev == world.id(0))
        .max_by_key(|op| op.seq);
    let last = last.unwrap();
    let later = Op {
        prev: Heads::from([OpId::of(b"this one never comes")]),
        ..last
    };
    let sig = "0".repeat(128);
    let op = serde_json::to_string(&later).unwrap();
    forged.push(Signed { op, sig });

    let together = [forged.clone(), good.ops.clone(), good.ops.clone()].concat();
    let report = world.devices[1].store.ingest(Incoming {
        ops: together,
        blobs: good.blobs.clone(),
    });
    let expected = Ingested {
        added: 3,
        refused: forged.len(),
        ..Ingested::default()
    };
    assert_eq!(report.unwrap(), expected);

    let before = Incoming {
        ops: forged,
        blobs: HashMap::new(),
    };
    let report = world.devices[2].store.ingest(before).unwrap();
    assert_eq!(
        report,
        Ingested {
            added: 0,
            ..expected
        }
    );
    world.send(0, 2);
    for item in &items {
        for device in &world.devices {
            assert_eq!(device.text(item).as_deref(), Some("real"));
        }
    }
}

#[test]
fn missing_changes_are_noticed() {
    let mut world = World::new(3);
    let item = ItemId::random();
    world.devices[0].put(&item, Kind::Fact, "one", false);
    world.send(0, 1);
    world.devices[1].put(&item, Kind::Fact, "two", false);
    // The storage holds back what device 0 wrote.
    let mut incoming = world.devices[1].everything();
    incoming.ops.retain(|s| !s.op.contains("\"one\""));
    let from_0 = world.id(0);
    let known = world.devices[2].store.heights()[&from_0];
    incoming.ops.retain(|s| {
        let op = s.read().unwrap();
        op.dev != from_0 || op.seq <= known
    });
    let useless = Blob::new(b"nobody asks for this".to_vec());
    incoming.blobs.insert(useless.digest(), useless.clone());
    let report = world.devices[2].store.ingest(incoming).unwrap();
    assert_eq!(report.added, 0);
    assert_eq!(report.missing, BTreeSet::from([from_0]));
    // The change of device 1 is kept together with its content, and nothing else.
    assert_eq!((report.left.ops.len(), report.left.blobs.len()), (1, 1));
    assert!(!report.left.blobs.contains_key(&useless.digest()));
    assert_eq!(world.devices[2].text(&item), None);
    world.send(1, 2);
    assert_eq!(world.devices[2].text(&item).as_deref(), Some("two"));
}

/// Somebody copies all files to another computer, and both go on.
#[test]
fn everything_counts_that_a_copied_computer_does() {
    let mut world = World::new(2);
    let twin_dir = tempfile::tempdir().unwrap();
    copy(world.devices[1].store.dir(), twin_dir.path());
    let key = world.devices[1].store.key().clone();
    let twin = Store::open(twin_dir.path(), key).unwrap();
    world.devices.push(Device {
        store: twin,
        _dir: twin_dir,
    });
    let (one, two) = (ItemId::random(), ItemId::random());
    world.devices[1].put(&one, Kind::Fact, "original", false);
    world.devices[2].put(&two, Kind::Fact, "copy", false);
    world.devices[2].put(&two, Kind::Fact, "copy again", false);
    world.sync_all();
    let id = world.id(1);
    for device in &world.devices {
        assert_eq!(device.text(&one).as_deref(), Some("original"));
        assert_eq!(device.text(&two).as_deref(), Some("copy again"));
        assert_eq!(device.last(&id).len(), 2);
    }
    // The next change comes after both of them.
    world.devices[2].put(&one, Kind::Fact, "both", false);
    world.sync_all();
    for device in &world.devices {
        assert_eq!(device.text(&one).as_deref(), Some("both"));
        assert_eq!(device.last(&id).len(), 1);
    }
}

#[test]
fn many_programs_on_one_computer() {
    let world = World::new(1);
    let dir = world.devices[0].store.dir().to_owned();
    let key = world.devices[0].store.key().clone();
    let before = world.devices[0].store.entries().count();
    std::thread::scope(|scope| {
        for t in 0..4 {
            let (dir, key) = (dir.clone(), key.clone());
            scope.spawn(move || {
                let mut store = Store::open(&dir, key).unwrap();
                for i in 0..10 {
                    store
                        .write(|w| {
                            let body = w.add_body(&Body {
                                text: format!("{t} {i}"),
                                ..Body::default()
                            })?;
                            w.add(Action::Put {
                                item: ItemId::random(),
                                kind: Kind::Fact,
                                parents: vec![],
                                body,
                                ok: false,
                                hold: false,
                            })
                        })
                        .unwrap();
                }
            });
        }
    });
    let store = Store::open(&dir, key).unwrap();
    assert_eq!(store.entries().count(), before + 40);
    let mut texts: Vec<String> = store
        .state()
        .items
        .values()
        .map(|i| i.current(&store).unwrap().body.text.clone())
        .collect();
    texts.sort();
    texts.dedup();
    assert_eq!(texts.len(), 40);
}

#[derive(Debug, Clone)]
enum Step {
    Edit(usize, usize, usize, u8),
    Skill(usize, usize, u8, bool),
    Decide(usize, usize, bool),
    Delete(usize, usize),
    Forget(usize, usize),
    Send(usize, usize),
}

fn step() -> impl Strategy<Value = Step> {
    let dev = 0..3_usize;
    prop_oneof![
        6 => (dev.clone(), 0..2_usize, 0..4_usize, any::<u8>()).prop_map(|(d, i, l, w)| Step::Edit(d, i, l, w)),
        3 => (dev.clone(), 2..4_usize, any::<u8>(), any::<bool>()).prop_map(|(d, i, w, ok)| Step::Skill(d, i, w, ok)),
        3 => (dev.clone(), 2..4_usize, any::<bool>()).prop_map(|(d, i, yes)| Step::Decide(d, i, yes)),
        1 => (dev.clone(), 0..4_usize).prop_map(|(d, i)| Step::Delete(d, i)),
        1 => (dev.clone(), 0..4_usize).prop_map(|(d, i)| Step::Forget(d, i)),
        5 => (dev.clone(), dev).prop_map(|(a, b)| Step::Send(a, b)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, max_shrink_iters: 200, ..ProptestConfig::default() })]

    /// Whatever people do on three devices and however the changes travel: in the end all three
    /// show exactly the same, and so does a device that reads everything at once.
    #[test]
    fn all_devices_end_up_the_same(steps in proptest::collection::vec(step(), 1..40)) {
        let mut world = World::new(3);
        let items: Vec<ItemId> = (0..4).map(|_| ItemId::random()).collect();
        for step in steps {
            match step {
                Step::Edit(d, i, line, word) => {
                    let text = world.devices[d].text(&items[i]).unwrap_or("a\nb\nc\nd\n".into());
                    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
                    lines[line] = format!("word {word}");
                    world.devices[d].put(&items[i], Kind::Fact, &(lines.join("\n") + "\n"), false);
                }
                Step::Skill(d, i, word, ok) => {
                    world.devices[d].put(&items[i], Kind::Skill, &format!("skill {word}"), ok);
                }
                Step::Decide(d, i, yes) => {
                    let Some(item) = world.devices[d].store.state().items.get(&items[i]) else { continue };
                    let Some(op) = item.waiting().first().map(|v| v.op.clone()) else { continue };
                    let item = items[i].clone();
                    world.devices[d].write(|w| w.add(if yes {
                        Action::Approve { item, op }
                    } else {
                        Action::Reject { item, op }
                    }));
                }
                Step::Delete(d, i) => {
                    let Some(item) = world.devices[d].store.state().items.get(&items[i]) else { continue };
                    let action = Action::Delete { item: items[i].clone(), kind: item.kind, parents: item.tips(), by: Author::person() };
                    world.devices[d].write(|w| w.add(action));
                }
                Step::Forget(d, i) => {
                    let Some(item) = world.devices[d].store.state().items.get(&items[i]) else { continue };
                    let blobs = item.versions.iter().filter_map(|v| v.body.clone()).collect();
                    let action = Action::Forget { item: items[i].clone(), blobs };
                    world.devices[d].write(|w| w.add(action));
                }
                Step::Send(a, b) => if a != b { world.send(a, b); },
            }
        }
        world.sync_all();
        let genesis = world.devices[0].store.signed_genesis().clone();
        world.join(SecretKey::generate(), &genesis);
        let report = world.send(1, 3);
        prop_assert!(report.left.ops.is_empty() && report.missing.is_empty() && report.refused == 0);
        let first = world.devices[0].view();
        for device in &world.devices[1..] {
            prop_assert_eq!(&first, &device.view());
        }
        // Opening the files again gives the same as well.
        let device = &world.devices[2].store;
        let again = Store::open(device.dir(), device.key().clone()).unwrap();
        prop_assert_eq!(again.state().items.len(), device.state().items.len());
        prop_assert_eq!(again.heights(), device.heights());
    }
}

fn all_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(all_files(&path));
        } else {
            found.push(path);
        }
    }
    found
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    for file in all_files(from) {
        let target = to.join(file.strip_prefix(from).unwrap());
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(&file, &target).unwrap();
    }
}
