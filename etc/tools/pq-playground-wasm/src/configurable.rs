use alloy_primitives::{Address, B256, Bytes, U256};
use alloy_sol_types::SolCall;
use base_common_consensus::{
    TxBaseAccountConfig, TxBaseAccountOwner, TxBaseConfigAuth, TxBaseConstants,
};
use base_common_precompiles::IConfigurableAccounts;

use crate::{PlaygroundCall, PlaygroundError, PlaygroundKey};

/// A configurable account's stable address and current configuration preimage.
#[derive(Debug, Clone)]
pub struct ConfigurableAccount {
    address: Address,
    config: TxBaseAccountConfig,
}

impl ConfigurableAccount {
    /// Creates the genesis configuration, sorting weighted owners by address.
    pub fn derive(
        salt: B256,
        threshold: u8,
        owners: Vec<(Address, u8)>,
    ) -> Result<Self, PlaygroundError> {
        let config = Self::build_config(salt, 0, threshold, owners)?;
        Ok(Self { address: config.account(), config })
    }

    /// Loads a configuration preimage for an existing address (which is fixed across rotations).
    pub fn from_encoded(address: Address, encoded: &[u8]) -> Result<Self, PlaygroundError> {
        let config =
            TxBaseAccountConfig::decode_exact(encoded).ok_or(PlaygroundError::InvalidConfig)?;
        if config.version == 0 && config.account() != address {
            return Err(PlaygroundError::InvalidConfig);
        }
        Ok(Self { address, config })
    }

    /// Stable account address, derived from its genesis configuration.
    pub const fn address(&self) -> Address {
        self.address
    }

    /// Configuration supplied in the auth blob.
    pub const fn config(&self) -> &TxBaseAccountConfig {
        &self.config
    }

    /// Builds a call to read the onchain configuration hash.
    pub fn get_config_hash(&self) -> PlaygroundCall {
        PlaygroundCall {
            to: TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR,
            value: U256::ZERO,
            data: IConfigurableAccounts::getConfigHashCall { account: self.address }
                .abi_encode()
                .into(),
        }
    }

    /// Builds the owner rotation call and the account state to use after its inclusion.
    pub fn update_config(
        &self,
        threshold: u8,
        owners: Vec<(Address, u8)>,
    ) -> Result<(PlaygroundCall, Self), PlaygroundError> {
        let version = self.config.version.checked_add(1).ok_or(PlaygroundError::InvalidConfig)?;
        let config = Self::build_config(self.config.salt, version, threshold, owners)?;
        let data = IConfigurableAccounts::updateConfigCall {
            currentConfig: self.config.encoded().into(),
            threshold,
            owners: config
                .owners
                .iter()
                .map(|owner| IConfigurableAccounts::Owner {
                    owner: owner.owner,
                    weight: owner.weight,
                })
                .collect(),
        }
        .abi_encode()
        .into();
        let call = PlaygroundCall {
            to: TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR,
            value: U256::ZERO,
            data,
        };
        Ok((call, Self { address: self.address, config }))
    }

    /// The configurable-account auth blob signed by `keys` (spec section 4), or one of the final
    /// shape when `hash` is `None`. Signers below the threshold are allowed, so the node's
    /// rejection can be shown; a signer set that is not minimal is refused unless
    /// `require_minimal` is false.
    pub(super) fn auth(
        &self,
        keys: &[&PlaygroundKey],
        hash: Option<B256>,
        require_minimal: bool,
    ) -> Result<Bytes, PlaygroundError> {
        if keys.len() > self.config.owners.len() {
            return Err(PlaygroundError::InvalidConfigSigners);
        }
        let mut signers = keys
            .iter()
            .map(|&key| {
                let address = key.address();
                self.config
                    .weight_of(address)
                    .map(|weight| (address, key, u16::from(weight)))
                    .ok_or(PlaygroundError::InvalidConfigSigners)
            })
            .collect::<Result<Vec<_>, _>>()?;
        signers.sort_unstable_by_key(|&(address, _, _)| address);
        if signers.windows(2).any(|pair| pair[0].0 == pair[1].0)
            || !(1..=TxBaseConfigAuth::MAX_SIGNATURES).contains(&signers.len())
        {
            return Err(PlaygroundError::InvalidConfigSigners);
        }
        let threshold = u16::from(self.config.threshold);
        let total: u16 = signers.iter().map(|&(_, _, weight)| weight).sum();
        let lightest = signers.iter().map(|&(_, _, weight)| weight).min().unwrap_or_default();
        if require_minimal && total - lightest >= threshold {
            return Err(PlaygroundError::NonMinimalSigners(lightest));
        }
        let digest = hash.map(|hash| self.config.owner_digest(hash, self.address));
        let signatures: Vec<_> =
            signers.iter().map(|&(_, key, _)| key.tx_auth(digest, false, false)).collect();
        let signatures: Vec<_> = signatures.iter().map(Bytes::as_ref).collect();
        Ok(TxBaseConfigAuth::encode(&self.config, &signatures).into())
    }

    fn build_config(
        salt: B256,
        version: u64,
        threshold: u8,
        owners: Vec<(Address, u8)>,
    ) -> Result<TxBaseAccountConfig, PlaygroundError> {
        if owners.len() > TxBaseAccountConfig::MAX_OWNERS {
            return Err(PlaygroundError::InvalidConfig);
        }
        let mut owners: Vec<_> = owners
            .into_iter()
            .map(|(owner, weight)| TxBaseAccountOwner { owner, weight })
            .collect();
        owners.sort_unstable_by_key(|owner| owner.owner);
        let config = TxBaseAccountConfig { salt, version, threshold, owners };
        config.is_well_formed().then_some(config).ok_or(PlaygroundError::InvalidConfig)
    }
}
