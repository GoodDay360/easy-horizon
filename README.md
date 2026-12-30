<h1 align="center">Easy Horizon</h1>

<p align="center">
  <b>The Horizon launcher, offline accounts only.</b><br>
  Play Horizon under an offline name: no Microsoft sign-in.
</p>

<p align="center">
  <a href="https://github.com/GoodDay360/easy-horizon/releases/latest"><img src="docs/media/readme/download-button.png" alt="Download Easy Horizon for Windows, macOS and Linux" width="400"></a><br>
  <sub>Windows: <code>easy-horizon-setup.exe</code> · Linux: <code>easy-horizon-linux-x86_64.AppImage</code> · macOS: <code>easy-horizon-macos-arm64.dmg</code></sub>
</p>

**Linux, in one command** (installs for your user, adds it to your applications menu, and keeps it
updated; no sudo):

```sh
curl -fsSL https://raw.githubusercontent.com/GoodDay360/easy-horizon/main/install.sh | bash
```

To remove it: `curl -fsSL https://raw.githubusercontent.com/GoodDay360/easy-horizon/main/install.sh | bash -s -- --uninstall`

> [!IMPORTANT]
> **Offline accounts only.** Easy Horizon has no Microsoft sign-in: you add an offline name
> (3–16 letters, digits or `_`) and play as it. Skins, capes, the Wardrobe and the Shop need a
> Microsoft account, so they aren't here, and online-mode servers won't let an offline name join.
>
> **The game files download for you.** On first Play, Easy Horizon downloads the Minecraft: Java
> Edition files it needs (the client jar, libraries and assets) directly from Mojang's public
> servers and prepares them, with no Microsoft sign-in and no Minecraft install needed. It reads
> the game version from the installed Horizon build, so newer Minecraft releases work as soon as
> Horizon supports them.

What Easy Horizon changes from upstream Horizon:

- **Offline names** instead of Microsoft accounts.
- **Direct game download:** the Minecraft files come straight from Mojang; no existing install or
  copying from another launcher.
- **One-command server setup:** `horizon-server start` downloads and prepares the Minecraft server
  files from Mojang on first start when they're missing, with no manual `import-resources` step and
  no Java install needed.
- **Cloudflare Tunnel:** join servers shared through a Cloudflare Tunnel from a built-in bridge;
  no cloudflared install, and the bridge stays up after the launcher closes.
- **Game versions straight from upstream Horizon:** Stable follows upstream's main builds, and
  Nightly adds upstream's mirror builds too.
- **Updates itself** from this repository's releases, signed with this project's own key.
- **Missing libraries and native files:** any library or native linker file the game needs (such
  as LWJGL and its natives on Windows, macOS and Linux) is downloaded and checked instead of
  stopping Play.

Easy Horizon is an unofficial fork, not made by or affiliated with the Horizon team, Mojang or
Microsoft. Everything below is upstream Horizon's own README.

---

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/readme/title-dark.png">
    <img src="docs/media/readme/title-light.png" alt="Horizon" width="320">
  </picture>
</p>

<p align="center">
  <b>Minecraft 26.4.1, rewritten from scratch in Rust.</b><br>
  Play on existing worlds and servers.
</p>

<p align="center">
  <a href="https://playhorizon.dev/download"><img src="docs/media/readme/download-button.png" alt="Download the Horizon launcher for Windows, macOS and Linux" width="400"></a><br>
  <sub>You need your own copy of Minecraft: Java Edition. Download Horizon only from playhorizon.dev or this repository's <a href="https://github.com/horizon-rust/horizon/releases">Releases</a>. Other sources are not Horizon. See <a href="docs/security.md#official-download-sources">official download sources</a>.</sub>
</p>

<p align="center">
  <a href="https://playhorizon.dev/docs/install"><b>Install guide</b></a> ·
  <a href="https://playhorizon.dev/docs/"><b>Docs</b></a> ·
  <a href="https://playhorizon.dev/mods"><b>Mods</b></a> ·
  <a href="#official-smp"><b>SMP</b></a> ·
  <a href="https://discord.gg/playhorizon"><b>Discord</b></a>
</p>

<p align="center">
  <img src="docs/media/readme/hero-lookout.webp" alt="A player's view from a wooden lookout over a village: a friend in diamond armour sneaks at the edge while a creeper flashes white behind her, another friend rides a horse between the houses below, and forest, snowy peaks and the sea run to the horizon" width="100%">
</p>

<p align="center">
  <img src="docs/media/readme/signs.webp" alt="Three wooden signs: 3.5x faster start than modded Java, 38 percent more FPS than Java with Sodium, and a mod API to port your mods to Rust" width="100%">
</p>

<p align="center">
  <sub>*<a href="benchmarks/perf/windows-9800x3d-5080-2026-10-29.md">October 2026 benchmark</a> of Horizon v0.2.97 against Java Edition 26.3 with Sodium, Lithium, FerriteCore and ImmediatelyFast on a Ryzen 7 9800X3D with an RTX 5080. More computers on the <a href="https://playhorizon.dev/benchmarks">benchmarks page</a>.</sub>
</p>

<h2 align="center">Official SMP</h2>

<p align="center">
  Our community survival server at <code>play.playhorizon.dev</code> runs on Horizon's own Rust server.<br>
  Everyone is welcome with Horizon or any 26.3+ client.
</p>

<h2 align="center">What you get</h2>

- **Vanilla Minecraft:** survival, creative and hardcore in every dimension, with the same terrain, mobs, villagers and redstone. Your saves open as they are.
- **Multiplayer:** play on vanilla and Horizon servers or over LAN, or share your world with friends by invite code. You can [host a server](https://playhorizon.dev/docs/hosting) too.
- **Mods:** Horizon's own mod system, with mods like zoom and a minimap, and shader packs. Browse the [catalogue](https://playhorizon.dev/mods) or [make a mod](https://playhorizon.dev/docs/make-a-mod).
- **Beyond vanilla:** terrain up to 1,024 chunks away, HDR, controller support, graphics presets and dynamic lights.
- **Dedicated server:** Server software for high performance, low memory usage, and near instant startup. See [the server benchmark](docs/performance/server-benchmarks.md).

<h2 align="center">What you need</h2>

- **Your own copy of Minecraft: Java Edition.** Horizon ships no Minecraft files. It builds them from the game you bought, so install version 26.4.1 and start it once.
- **Windows, macOS or Linux:** Windows on x64 or ARM64, macOS 12 or later, Linux on x86-64.

<h2 align="center">Made by the Horizon Team</h2>

<table align="center">
  <tr>
    <td align="center" width="140"><a href="https://github.com/kacpherek"><img src="https://github.com/kacpherek.png?size=160" width="80" alt="Kacper"><br><b>Kacper</b></a></td>
    <td align="center" width="140"><a href="https://github.com/Online5277"><img src="https://github.com/Online5277.png?size=160" width="80" alt="Cosmic"><br><b>Cosmic</b></a></td>
    <td align="center" width="140"><a href="https://github.com/levzzz5154"><img src="https://github.com/levzzz5154.png?size=160" width="80" alt="levzzz"><br><b>levzzz</b></a></td>
    <td align="center" width="140"><a href="https://github.com/rdbtCVS"><img src="https://github.com/rdbtCVS.png?size=160" width="80" alt="rdbt"><br><b>rdbt</b></a></td>
    <td align="center" width="140"><a href="https://github.com/dezer-x"><img src="https://github.com/dezer-x.png?size=160" width="80" alt="Anthony S"><br><b>Anthony S</b></a></td>
    <td align="center" width="140"><a href="https://github.com/NikitaMGrimm"><img src="https://github.com/NikitaMGrimm.png?size=160" width="80" alt="Nikita"><br><b>Nikita</b></a></td>
    <td align="center" width="140"><a href="https://github.com/ludovic111"><img src="https://github.com/ludovic111.png?size=160" width="80" alt="Ludovic Marie"><br><b>Ludovic Marie</b></a><br><sub>Founder</sub></td>
  </tr>
</table>

<p align="center">
  <sub>and everyone who has contributed</sub><br><br>
  <a href="https://github.com/horizon-rust/horizon/graphs/contributors">Everyone who has contributed to Horizon</a>
</p>

<p align="center">
  <sub>Sponsored by</sub><br><br>
  <a href="https://blacksmith.sh"><img src="docs/media/readme/blacksmith.png" alt="CI powered by Blacksmith" width="280" align="middle"></a>
  &nbsp;&nbsp;&nbsp;&nbsp;
  <a href="https://coderabbit.link/horizon">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/media/readme/coderabbit-dark.png">
      <source media="(prefers-color-scheme: light)" srcset="docs/media/readme/coderabbit-light.png">
      <img src="docs/media/readme/coderabbit-light.png" alt="Code reviews by CodeRabbit" width="260" align="middle">
    </picture>
  </a>
</p>

<p align="center">
  <a href="docs/native-client.md#run-from-a-checkout"><b>Build guide</b></a> ·
  <a href="docs/README.md"><b>Developer docs</b></a> ·
  <a href="CONTRIBUTING.md"><b>Contributing</b></a> ·
  <a href="GOVERNANCE.md"><b>Governance</b></a> ·
  <a href="https://opencollective.com/horizonrust"><b>Sponsor</b></a>
</p>

<sub>Horizon is released under the [GNU LGPL, version 3 or later](LICENSE), for the project's original work. Code merged before the move from MIT stays available under the [MIT licence](LICENSES/MIT.txt). Dependencies keep their own licences, see the [notices](THIRD_PARTY_NOTICES.md). Founded by [Ludovic Marie](https://lu4ovic.com) and built by the Horizon Team and [its contributors](https://github.com/horizon-rust/horizon/graphs/contributors) (GitLab period: [credits](docs/gitlab-period-credits.md)). You can support it on [Open Collective](https://opencollective.com/horizonrust) (fiscally hosted by [Open Source Collective](https://opencollective.com/opensource)), where every income and expense is public.</sub>

<sub>NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT. Minecraft is a trademark of Mojang Synergies AB; its code and assets belong to Mojang and Microsoft under the [Minecraft EULA](https://www.minecraft.net/en-us/eula).</sub>
