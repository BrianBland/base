//! The registered public keys a Base transaction's key-omitted auth blobs need.

use alloy_primitives::{Address, Bytes};
use base_common_consensus::{TxBaseRegisteredKeyAuth, TxBaseSigned};
use base_common_pq::{PqKeyRegistry, PqScheme};

use crate::TxAuthError;

/// The key registry entries of the named sender and payer of a transaction
/// whose auth blob omits its public key ([`TxBaseRegisteredKeyAuth`]), read
/// from state by the caller before authorization
/// ([`TransactionAuthorizer::authorize_with_payer`](crate::TransactionAuthorizer::authorize_with_payer)).
///
/// Entries never change once written, so a set loaded from some state stays
/// valid in every later state that still contains the registration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegisteredKeys {
    /// Each key-omitted account and the code at its entry address, empty when
    /// it has no entry.
    entries: Vec<(Address, Bytes)>,
}

impl RegisteredKeys {
    /// The named sender and the named payer of `signed`, in that order, whose
    /// auth blob is a [`TxBaseRegisteredKeyAuth`].
    pub fn accounts(signed: &TxBaseSigned) -> impl Iterator<Item = Address> {
        let tx = signed.tx();
        let sender =
            tx.sender.filter(|_| TxBaseRegisteredKeyAuth::parse(signed.sender_auth()).is_some());
        let payer = tx
            .payer
            .filter(|_| !tx.is_open_payer())
            .filter(|_| TxBaseRegisteredKeyAuth::parse(signed.payer_auth()).is_some());
        sender.into_iter().chain(payer)
    }

    /// Reads the entry of every account of [`Self::accounts`] with
    /// `code_at`, which returns the code of an address (empty when it has
    /// none). Nothing is read for a transaction that carries its keys.
    ///
    /// # Errors
    /// The first error of `code_at`.
    pub fn load<E>(
        signed: &TxBaseSigned,
        mut code_at: impl FnMut(Address) -> Result<Bytes, E>,
    ) -> Result<Self, E> {
        let entries = Self::accounts(signed)
            .map(|account| Ok((account, code_at(PqKeyRegistry::entry_address(account))?)))
            .collect::<Result<_, E>>()?;
        Ok(Self { entries })
    }

    /// The `scheme` public key registered for `account`, if any.
    pub fn key_of(&self, account: Address, scheme: PqScheme) -> Option<&[u8]> {
        let (_, code) = self.entries.iter().find(|(entry, _)| *entry == account)?;
        PqKeyRegistry::decode_entry(code)
            .filter(|(registered, _)| *registered == scheme)
            .map(|(_, public_key)| public_key)
    }

    /// Requires, for every loaded account, an entry whose key derives that
    /// account, so a caller that does not verify signatures (gas estimation)
    /// rejects what authorization would.
    ///
    /// # Errors
    /// [`TxAuthError::KeyNotRegistered`] for an account with no entry, and
    /// [`TxAuthError::SignerMismatch`] for an entry holding another account's
    /// key (reachable only through a state override).
    pub fn require_all(&self) -> Result<(), TxAuthError> {
        let scheme = PqKeyRegistry::SCHEME;
        for (account, _) in &self.entries {
            let key = self.key_of(*account, scheme).ok_or(TxAuthError::KeyNotRegistered)?;
            if scheme.address(key) != *account {
                return Err(TxAuthError::SignerMismatch);
            }
        }
        Ok(())
    }
}
