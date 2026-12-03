# Hyper Ouie Cloud III Bazzite

Réglages simples du casque **HyperX Cloud III** sous Linux (PipeWire), à la place de NGENUITY qui n'existe que sous Windows.

- **Égaliseur** 10 bandes avec préréglages (Jeux, Basses, Films, Musique, Voix), réglé en direct sans coupure.
- **Son surround 7.1 virtuel** : PipeWire `filter-chain` + spatialiseur SOFA (HRTF MIT KEMAR).
- **Micro** : réduction de bruit et volume automatique (WebRTC, `module-echo-cancel`), bouton « Tester le micro ».
- **Retour micro** (sidetone) : rapport HID 0x20 0x86 (marche/arrêt), comme HeadsetControl.

La chaîne d'effets tourne dans un service utilisateur `hyperouie.service` (`pipewire -c ~/.config/HyperOuie/hyperouie-pipewire.conf`).
Une règle udev facultative (`/etc/udev/rules.d/70-hyperouie-casque.rules`, installée avec pkexec) donne l'accès HID et lie le service au branchement du casque.

Construction : `./build-appimage.sh` dans la distrobox `rustbuild`.

Licence MIT. Le fichier HRTF `resources/kemar.sofa` vient de la base MIT KEMAR (Gardner & Martin, MIT Media Lab).
