# Hyper Ouie Cloud III Bazzite

Réglages simples du casque **HyperX Cloud III** sous Linux (Bazzite, Fedora… avec PipeWire), à la place de NGENUITY qui n'existe que sous Windows.

![Hyper Ouie Cloud III Bazzite](docs/screenshot.png)

![Son 3D et micro](docs/screenshot-micro.png)

## Ce que fait l'app

- **Égaliseur** 10 bandes avec préréglages (Jeux, Basses, Films, Musique, Voix), réglé en direct sans coupure du son.
- **Son surround 7.1 virtuel** : les jeux voient un casque 7.1 et chaque son est placé autour de toi (HRTF MIT KEMAR).
- **Micro** : réduction du bruit et volume de voix automatique (WebRTC), bouton « Tester le micro ».
- **Retour micro** (t'entendre dans le casque quand tu parles).
- Les réglages restent actifs après un redémarrage ; mise à jour automatique depuis les releases.

## Installation

1. Télécharge `HyperOuieCloudIIIBazzite-<version>-linux-x86_64.AppImage` depuis la [dernière release](https://github.com/VGioM/HyperOuieCloudIIIBazzite/releases/latest).
2. Rends-la exécutable (clic droit → Propriétés → Exécutable) et lance-la.
3. Branche le casque et appuie sur **Activer Hyper Ouie**.

Le casque n'a pas de réduction de bruit active (ANC). La mise à jour du firmware du casque se fait seulement avec NGENUITY sous Windows.

## Comment ça marche

La chaîne d'effets tourne dans un service utilisateur `hyperouie.service` (`pipewire -c ~/.config/HyperOuie/hyperouie-pipewire.conf`) : un `filter-chain` (égaliseur à biquads, spatialiseur SOFA) et un `module-echo-cancel` WebRTC pour le micro.
Une règle udev facultative (`/etc/udev/rules.d/70-hyperouie-casque.rules`, installée avec pkexec) donne l'accès HID au casque (retour micro : rapport 0x20 0x86, comme HeadsetControl) et lie le service au branchement du casque.

Construction : `./build-appimage.sh` dans une distrobox Fedora avec Rust ; publication : `./release.sh "notes"`.

## Licence

MIT. Le fichier HRTF `resources/kemar.sofa` vient de la base MIT KEMAR (Bill Gardner et Keith Martin, MIT Media Lab).
