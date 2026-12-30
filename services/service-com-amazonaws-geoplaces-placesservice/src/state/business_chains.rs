// SPDX-License-Identifier: CC0-1.0

//! How a BUSINESS CHAIN is identified and filtered on.
//!
//! A `BusinessChain` is reported with an `Id` and a `Name` ("the Business Chain
//! Id", `BusinessChain`), and `SearchNearbyFilter$IncludeBusinessChains` /
//! `$ExcludeBusinessChains` name "the Business Chains associated with the place" by
//! either of them. Minting that id and matching a filter entry against it are two
//! halves of one rule, so they live together here — beside the Category IDs
//! (`super::categories`), the other dimension a place is filtered on by a named
//! vocabulary.

use super::*;

/// The `Id` this service reports for the business chain whose name is `name`:
/// the name with the space between its words written as `_`, which is the one
/// punctuation-free token a chain is identified by — `BusinessChain$Id` is "the
/// Business Chain Id" beside the `Name` it is derived from, so a chain named in
/// several words is identified by one word and a chain named in one is
/// identified by its name.
///
/// Minting an id and filtering on one go through this ONE function, as they do
/// for a food type ([`food_type_id`]): the id a result hands out has to be the id
/// a filter derives for the same name, or a client feeding back a reported `Id`
/// would filter on a token nothing compares against.
pub fn business_chain_id(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join("_")
}

impl PlaceRecord {
    /// Does this place belong to one of the named business chains (by id or by
    /// name)? A chain is reported with its name and the identifier derived from
    /// it ([`business_chain_id`]), so the one comparison accepts either reported
    /// form.
    pub fn has_business_chain(&self, chains: &[String]) -> bool {
        self.business_chains.iter().any(|chain| {
            let id = business_chain_id(chain);
            chains.iter().any(|wanted| {
                wanted.eq_ignore_ascii_case(chain) || wanted.eq_ignore_ascii_case(&id)
            })
        })
    }
}
