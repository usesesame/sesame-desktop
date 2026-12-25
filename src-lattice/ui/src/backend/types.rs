use latticeui::secret::Secret;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VaultCapabilities {
    pub folders: bool,
    pub bulk_and_favourite: bool,
    pub secret_release: bool,
    pub extended_records: bool,
    pub create_notes: bool,
    pub create_items: bool,
    pub lifecycle: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecordKind {
    #[default]
    Login,
    Identity,
    Card,
    Wifi,
    SshKey,
    SoftwareLicense,
    CustomRecord,
    SecureNote,
    Document,
}

impl RecordKind {
    pub const ALL: [RecordKind; 9] = [
        Self::Login,
        Self::Card,
        Self::SecureNote,
        Self::Identity,
        Self::Wifi,
        Self::SshKey,
        Self::SoftwareLicense,
        Self::Document,
        Self::CustomRecord,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Identity => "identity",
            Self::Card => "card",
            Self::Wifi => "wifi",
            Self::SshKey => "ssh-key",
            Self::SoftwareLicense => "software-license",
            Self::CustomRecord => "custom-record",
            Self::SecureNote => "secure-note",
            Self::Document => "document",
        }
    }

    pub(crate) fn in_a_sentence(self) -> String {
        match self {
            Self::Wifi | Self::SshKey => self.label().into(),
            _ => self.label().to_lowercase(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Login => "Login",
            Self::Identity => "Identity",
            Self::Card => "Card",
            Self::Wifi => "Wi-Fi network",
            Self::SshKey => "SSH key",
            Self::SoftwareLicense => "Software licence",
            Self::CustomRecord => "Custom record",
            Self::SecureNote => "Secure note",
            Self::Document => "Document",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Login => "globe",
            Self::Identity => "user",
            Self::Card => "card",
            Self::Wifi => "wifi",
            Self::SshKey => "key",
            Self::SoftwareLicense => "license",
            Self::CustomRecord => "custom",
            Self::SecureNote => "note",
            Self::Document => "id-card",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomFieldMeta {
    pub label: String,
    pub value: String,
    pub sensitive: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AttachmentMeta {
    pub id: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub mime: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredField {
    pub key: Option<&'static str>,
    pub date: bool,
    pub label: String,
    pub value: String,
    pub slot: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ItemPayload {
    Stored {
        attachments: Vec<AttachmentMeta>,
        id: String,
        kind: RecordKind,
        fields: Vec<StoredField>,
    },
    #[default]
    Login,
    Identity {
        full_name: String,
        email: String,
        phone: String,
        address: String,
        company: String,
    },
    Card {
        holder: String,
        brand: String,
        last4: String,
        expiry_month: String,
        expiry_year: String,
        has_number: bool,
        has_cvv: bool,
    },
    Wifi {
        ssid: String,
        security: String,
        has_passphrase: bool,
    },
    SshKey {
        key_type: String,
        public_key: String,
        fingerprint: String,
        has_private_key: bool,
        has_passphrase: bool,
    },
    SoftwareLicense {
        product: String,
        registered_email: String,
        expiry: String,
        has_license_key: bool,
    },
    CustomRecord {
        category: String,
        fields: Vec<CustomFieldMeta>,
    },
    SecureNote {
        locked: bool,
        body: String,
    },
    Document {
        description: String,
        attachments: Vec<AttachmentMeta>,
    },
}

impl ItemPayload {
    pub fn kind(&self) -> RecordKind {
        match self {
            Self::Stored { kind, .. } => *kind,
            Self::Login => RecordKind::Login,
            Self::Identity { .. } => RecordKind::Identity,
            Self::Card { .. } => RecordKind::Card,
            Self::Wifi { .. } => RecordKind::Wifi,
            Self::SshKey { .. } => RecordKind::SshKey,
            Self::SoftwareLicense { .. } => RecordKind::SoftwareLicense,
            Self::CustomRecord { .. } => RecordKind::CustomRecord,
            Self::SecureNote { .. } => RecordKind::SecureNote,
            Self::Document { .. } => RecordKind::Document,
        }
    }

    pub fn default_for(kind: RecordKind) -> Self {
        match kind {
            RecordKind::Login => Self::Login,
            RecordKind::Identity => Self::Identity {
                full_name: String::new(),
                email: String::new(),
                phone: String::new(),
                address: String::new(),
                company: String::new(),
            },
            RecordKind::Card => Self::Card {
                holder: String::new(),
                brand: "Visa".into(),
                last4: String::new(),
                expiry_month: String::new(),
                expiry_year: String::new(),
                has_number: false,
                has_cvv: false,
            },
            RecordKind::Wifi => Self::Wifi {
                ssid: String::new(),
                security: "WPA3".into(),
                has_passphrase: false,
            },
            RecordKind::SshKey => Self::SshKey {
                key_type: "Ed25519".into(),
                public_key: String::new(),
                fingerprint: String::new(),
                has_private_key: false,
                has_passphrase: false,
            },
            RecordKind::SoftwareLicense => Self::SoftwareLicense {
                product: String::new(),
                registered_email: String::new(),
                expiry: String::new(),
                has_license_key: false,
            },
            RecordKind::CustomRecord => Self::CustomRecord {
                category: "General".into(),
                fields: Vec::new(),
            },
            RecordKind::SecureNote => Self::SecureNote {
                locked: false,
                body: String::new(),
            },
            RecordKind::Document => Self::Document {
                description: String::new(),
                attachments: Vec::new(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretField {
    Username,
    Website,
    Password,
    CardNumber,
    CardCvv,
    WifiPassphrase,
    SshPrivateKey,
    SshPassphrase,
    LicenseKey,
    SecureNoteBody,
    BackupCodes,
    CustomField(usize),
    Imported(usize),
}

impl SecretField {
    pub fn is_sensitive(self) -> bool {
        !matches!(self, Self::Username | Self::Website)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Username => "Username",
            Self::Website => "Website",
            Self::Password => "Password",
            Self::CardNumber => "Card number",
            Self::CardCvv => "Security code",
            Self::WifiPassphrase => "Wi-Fi password",
            Self::SshPrivateKey => "Private key",
            Self::SshPassphrase => "Passphrase",
            Self::LicenseKey => "License key",
            Self::SecureNoteBody => "Secure note",
            Self::BackupCodes => "Backup codes",
            Self::CustomField(_) => "Secret field",
            Self::Imported(_) => "Imported field",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseKind {
    Copy,
    Reveal,
    AutoType,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BulkMutation {
    SetFavourite {
        ids: Vec<String>,
        favourite: bool,
    },
    MoveFolder {
        ids: Vec<String>,
        folder_id: Option<String>,
    },
    AddTag {
        ids: Vec<String>,
        tag: String,
    },
    Delete {
        ids: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderOp {
    Create(String),
    Rename { id: String, name: String },
    Delete(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachmentOp {
    Add {
        file_name: String,
        size_bytes: u64,
        mime: String,
    },
    Remove {
        attachment_id: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockMethod {
    Password,
    Pin,
    RecoveryKit,
    WindowsHello,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetentionPolicy {
    Days7,
    Days30,
    Days90,
    Off,
}

impl RetentionPolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Days7 => "7 days",
            Self::Days30 => "30 days",
            Self::Days90 => "90 days",
            Self::Off => "Off",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityKind {
    PasswordCopied,
    PasswordRevealed,
    FieldCopied,
    TotpCopied,
    VaultUnlocked,
    VaultLocked,
    BackupCreated,
    BackupRestored,
}

impl ActivityKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::PasswordCopied => "Password copied",
            Self::PasswordRevealed => "Secret revealed",
            Self::FieldCopied => "Field copied",
            Self::TotpCopied => "Authenticator code copied",
            Self::VaultUnlocked => "Vault unlocked",
            Self::VaultLocked => "Vault locked",
            Self::BackupCreated => "Backup created",
            Self::BackupRestored => "Backup restored",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityEntry {
    pub id: u64,
    pub kind: ActivityKind,
    pub target: String,
    pub outcome: String,
    pub when: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryVersion {
    pub record_index: usize,
    pub revision: u64,
    pub title: String,
    pub username: String,
    pub site: String,
    pub notes: String,
    pub timestamp: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupRecord {
    pub id: String,
    pub created_at: String,
    pub item_count: usize,
    pub verified: bool,
    pub older_than_current: bool,
}

#[derive(Clone)]
pub struct TotpEntry {
    pub id: u64,
    pub issuer: String,
    pub account: String,
    pub secret_b32: Secret,
    pub period: u64,
    pub digits: u32,
}

#[derive(Clone)]
pub struct ReleaseReply {
    pub key: usize,
    pub field: SecretField,
    pub kind: ReleaseKind,
    pub secret: Secret,
}
