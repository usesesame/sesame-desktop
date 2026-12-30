# Complete export format

Settings, then Export and deletion, then Complete export writes one JSON file with every item in your vault. The file is not encrypted, so anyone who can
read it can read every password in it. An encrypted backup is the safer way to
move a vault between Sesame installs.

The file starts with `"format": "sesame-export"` and a `"version"`. This page
describes version 1. A later version may add fields, and it never removes or
renames a field within the same version number.

## Top level

| Field | Content |
| --- | --- |
| `format` | The text `sesame-export`. |
| `version` | The format version, `1`. |
| `exportedAt` | When the file was written, in seconds since 1 January 1970 UTC. |
| `vaultName` | The name of the vault. |
| `folders` | Folders. Each has an `id` and a `name`. |
| `logins` | Saved logins. |
| `identities` | Saved identities. |
| `secureNotes` | Secure notes. |
| `cards` | Payment cards. |
| `wifiNetworks` | Wi-Fi networks. |
| `sshKeys` | SSH keys. |
| `softwareLicenses` | Software licences. |
| `documents` | Documents, with their attachments. |
| `customRecords` | Custom records. |
| `trash` | Items deleted from the vault and not yet removed for good. |

Revision history, the sites where Sesame never offers to save and the email
alias settings are not exported.

## Items

Every item has an `id`, a `title` or `label`, the times `createdAt` and
`updatedAt` in seconds since 1 January 1970 UTC, a `revision` counter and a
`favourite` flag. Every item has `tags`, a list of text. An
item that is in a folder has a `folderId` that matches a folder in `folders`. A
field that was never set, such as `folderId` or `lastUsedAt`, is left out.

| List | Fields beyond the common ones |
| --- | --- |
| `logins` | `url`, `urls`, `username`, `email`, `password`, `totp`, `backupCodes`, `recoveryEmail`, `recoveryPhone`, `recoveryNotApplicable`, `notes`, `passwordUpdatedAt`, `importSource`, `legacyFields`, `customFields`, `matchRule`, `passkeys` |
| `identities` | `fullName`, `email`, `phone`, `addressLine1`, `addressLine2`, `city`, `region`, `postalCode`, `country`, `legacyFields` |
| `secureNotes` | `content`, `locked`, `legacyFields` |
| `cards` | `brand`, `cardholderName`, `number`, `expiryMonth`, `expiryYear`, `securityCode`, `notes`, `legacyFields` |
| `wifiNetworks` | `ssid`, `password`, `securityType`, `notes` |
| `sshKeys` | `keyType`, `publicKey`, `privateKey`, `passphrase`, `notes` |
| `softwareLicenses` | `productName`, `licenseKey`, `purchasedFrom`, `purchaseDate`, `notes` |
| `documents` | `documentType`, `documentNumber`, `issuingAuthority`, `issueDate`, `expiryDate`, `notes`, `attachments` |
| `customRecords` | `fields`, `notes` |

`totp` holds the authenticator secret or `otpauth` address exactly as it was
saved. `legacyFields` is a list of `{ "label", "value", "secret" }` that older
versions of Sesame wrote. `importSource` names the program a login was imported
from and is present only for an imported login. `locked` is present, and true,
only for a secure note that was locked with the master password. The export
still holds the text of a locked note. `fields` in a custom record is a list of
`{ "label", "value", "kind" }`, and a `kind` of `secret` marks a value that Sesame
hides on screen. `customFields` on a login has the same shape.
`matchRule` is `site` or `never` when a login has one, and it is left out for
the default `exact`.

`passkeys` is present only for a login that has one. Each passkey has
`credentialId`, `rpId`, `userHandle`, `username`, `userDisplayName`,
`privateKey` and `createdAt`. `rpId` is the website the passkey belongs to.
`credentialId`, `userHandle` and `privateKey` are URL-safe base64 without
padding, and `privateKey` holds the key in PKCS #8 form. Anyone with the private
key can sign in to that website as you.

## Attachments

An attachment has an `id`, a `filename`, a `contentType`, a `size` and `data`.
`size` is the length of the file in bytes, and `data` holds the file as URL-safe
base64 without padding.

## Trash

Each entry in `trash` is `{ "deletedAt", "item" }`. `deletedAt` is in seconds
since 1 January 1970 UTC. `item` has the fields of the item it was, plus a `kind`
that names its list: `login`, `identity`, `secure_note`, `card`, `wifi_network`,
`ssh_key`, `software_license`, `document` or `custom_record`.

## Readable CSV export

Settings, then Export and deletion, then Readable CSV export writes a logins
file and, when the vault has identities, a second file named after it with
`-identities` added. Neither file is encrypted. The logins file has the columns `name`,
`url`, `username`, `email`, `password`, `folder`, `totp`, `backup_codes`,
`recovery_email`, `recovery_phone`, `recovery_not_applicable`, `notes` and
`custom_fields`. The identities file has `label`, `full_name`, `email`, `phone`,
`address_line1`, `address_line2`, `city`, `region`, `postal_code` and `country`.
Passkeys, cards, secure notes, documents, SSH keys, Wi-Fi networks, licences,
custom records and Trash are left out, so use the complete export to take them.

A spreadsheet can run a cell that starts with `=`, `+`, `-`, `@`, a tab or a line
break as a formula. Sesame puts a `'` in front of every such value except
passwords, 2FA secrets and backup codes, which stay exact. Import the file as
plain text so a spreadsheet doesn't run those values, or use the complete export,
which keeps every value as it was saved.
