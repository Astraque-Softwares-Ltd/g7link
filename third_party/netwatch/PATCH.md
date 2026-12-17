# netwatch, patched

This is [netwatch](https://crates.io/crates/netwatch) 0.19.3 by the n0 team
(MIT OR Apache-2.0, see `LICENSE-MIT` and `LICENSE-APACHE`), with one change,
marked "G7 Link patch" in `src/interfaces.rs` and
`src/interfaces/netdev_impl.rs`, and written in `src/interfaces/beside_cable.rs`.

## The change

On Linux, a Wi-Fi address isn't among the machine's regular addresses while a
cable is in and has an address in the same network.

iroh offers every regular address to the other device, over mDNS and again
inside each connection, and the other device keeps the path that answered a
single round trip fastest. With a PC on the cable and the Wi-Fi of one
network, that was often the Wi-Fi: several times the delay, lost packets, and
a radio shared with the Bluetooth link. iroh's own address filter covers only
what's published, not what's sent inside a connection, so the list itself is
where it's decided.

- The Wi-Fi address is moved to the loopback list, not dropped. iroh reads
  that list to see which paths the machine can still send from, so a
  connection already on Wi-Fi goes on when the cable comes in, and moves once
  the cable's address answers. It's offered to peers only when there's no
  regular address at all, which can't be while a cable has one.
- It's back as soon as the cable is out or loses its address, through the same
  network-change events as before.
- An address the user picked in Settings isn't affected: iroh always offers the
  address a socket is bound to.
- Virtual interfaces (bridges, containers, VPNs) never count as a cable.

The tests of the rule are in `beside_cable.rs` and run with g7link-core's,
which includes that file; upstream's tests need its dev-dependencies, so they
aren't built here.

## Dropping it

Once iroh lets an app choose which local addresses it offers inside a
connection, remove this folder, the `[patch.crates-io]` entry in the workspace
`Cargo.toml` and the `beside_cable` module in `core/g7link-core/src/lib.rs`.
