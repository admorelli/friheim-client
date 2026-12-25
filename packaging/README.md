# Friheim client packaging

Player-facing downloads are not tar.gz archives:

- Linux: Flatpak bundle (`.flatpak`) and AppImage (`.AppImage`)
- Windows: `.zip`
- macOS: `.dmg` containing `Friheim.app`

Game data is not included. Players supply official kRO/iRO data; the launcher/client configuration points at Friheim servers. Version locking lives in the umbrella repository.
