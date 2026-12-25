use argon2::Params;

use crate::types::KdfParams;

#[cfg(not(debug_assertions))]
compile_error!("low-cost-test-kdf weakens key derivation and must never reach an optimised build");

const TEST_SALT_PREFIX: &[u8; 16] = b"sesame-test-salt";
const TEST_BLOCKS_PER_LANE: u32 = 8;

pub(crate) fn mark_salt(salt: &mut [u8; 32]) {
    salt[..TEST_SALT_PREFIX.len()].copy_from_slice(TEST_SALT_PREFIX);
}

pub(crate) fn lower_cost(salt: &mut Vec<u8>, params: &KdfParams, config: Params) -> Params {
    if !salt.starts_with(TEST_SALT_PREFIX) {
        return config;
    }
    let Ok(lowered) = Params::new(
        TEST_BLOCKS_PER_LANE * params.parallelism,
        1,
        params.parallelism,
        Some(32),
    ) else {
        return config;
    };
    salt.extend_from_slice(&params.memory_kib.to_le_bytes());
    salt.extend_from_slice(&params.iterations.to_le_bytes());
    lowered
}

#[cfg(test)]
mod tests {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

    use super::*;
    use crate::crypto::{default_kdf_params, derive_key, master_password_kdf_params};

    fn full_cost(params: &KdfParams) -> Params {
        Params::new(
            params.memory_kib,
            params.iterations,
            params.parallelism,
            Some(32),
        )
        .expect("config")
    }

    #[test]
    fn only_a_salt_made_by_this_build_is_derived_at_the_lower_cost() {
        let params = master_password_kdf_params();
        let mut made_here = URL_SAFE_NO_PAD.decode(&params.salt).expect("salt");
        let lowered = lower_cost(&mut made_here, &params, full_cost(&params));
        assert!(lowered.m_cost() < params.memory_kib);

        let mut from_a_file = vec![0x2a; 32];
        let kept = lower_cost(&mut from_a_file, &params, full_cost(&params));
        assert_eq!(kept.m_cost(), params.memory_kib);
        assert_eq!(kept.t_cost(), params.iterations);
        assert_eq!(from_a_file, vec![0x2a; 32]);
    }

    #[test]
    fn new_salts_still_differ() {
        assert_ne!(default_kdf_params().salt, default_kdf_params().salt);
    }

    #[test]
    fn a_changed_cost_setting_still_changes_the_key() {
        let params = default_kdf_params();
        let mut stronger = params.clone();
        stronger.memory_kib *= 2;
        let mut longer = params.clone();
        longer.iterations += 1;
        let key = derive_key("fictional password", &params).expect("key");
        for changed in [stronger, longer] {
            assert_ne!(
                *key,
                *derive_key("fictional password", &changed).expect("key")
            );
        }
    }
}
