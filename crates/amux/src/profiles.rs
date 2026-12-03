//! The profile verbs, on the front door.

use anyhow::Result;
use client::Installation;
use wire::{CreateProfileRequest, DeleteProfileRequest, RenameProfileRequest};

use crate::connect;

pub async fn list(door: &Installation) -> Result<()> {
    let listed = door.list_profiles().await.map_err(crate::refused)?;
    let width = listed
        .iter()
        .map(|profile| profile.label.len())
        .max()
        .unwrap_or(5)
        .max(5);
    println!("{:width$}  ID", "LABEL");
    for profile in listed {
        println!(
            "{:width$}  {}",
            profile.label,
            connect::profile_id(&profile)
        );
    }
    Ok(())
}

pub async fn create(door: &Installation, label: Option<String>) -> Result<()> {
    let created = door
        .create_profile(CreateProfileRequest { label })
        .await
        .map_err(crate::refused)?;
    println!(
        "Created profile {} ({}).",
        created.label,
        connect::profile_id(&created)
    );
    Ok(())
}

pub async fn rename(door: &Installation, reference: &str, name: &str) -> Result<()> {
    let profile = connect::select(door, Some(reference)).await?;
    let renamed = door
        .rename_profile(RenameProfileRequest {
            profile_id: profile.id.clone(),
            name: name.to_owned(),
        })
        .await
        .map_err(crate::refused)?;
    println!("Renamed profile {} to {}.", profile.label, renamed.label);
    Ok(())
}

pub async fn delete(door: &Installation, reference: &str) -> Result<()> {
    let profile = connect::select(door, Some(reference)).await?;
    door.delete_profile(DeleteProfileRequest {
        profile_id: profile.id.clone(),
    })
    .await
    .map_err(crate::refused)?;
    println!("Deleted profile {}.", profile.label);
    Ok(())
}
