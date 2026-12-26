# shared-values

The list of names and values one person's devices share: sign-ins, provider
keys, files Git does not have and what is known of each sandbox and repository. A name
is a path (`file/github.com/acme/shop//.env`), a value is bytes, and this crate
knows what neither means.

- **The newest change wins.** Every change carries a stamp: when it was made
  and by which device. There is no other merging, so a value has one writer in
  practice, and what two devices both write goes under two names.
- **Deleted stays deleted.** A deletion is a change like any other, kept as
  its stamp, so an old copy of the value cannot bring it back.
- **Setting a value always wins over what this device has seen,** even where
  its clock is behind the one that wrote it.

`List` is all of that, in memory and with the time given to it.
`ListFile` keeps one in an SQLite file of its own. The file is not the
profile's store on purpose: reports carry a copy of the store, and nothing
that makes a report may open this one.

Devices exchange the list over `PeerService.SyncShared`: each says the stamps
it holds and is sent what is newer, then every change as it is made. `node`'s
`shared` module does that, and decides which devices are given the list.
