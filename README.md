# rlbot-scratch-migrator

Migrate RLBot v4 Scratch bots to RLBot v5 for TurboWarp

> [!WARNING]
> This project is currently an experimental proof of concept.
> Conversion may be incomplete or produce unexpected results.

> [!IMPORTANT]
> Custom sprites are currently not supported.
> If custom sprites are detected, the migration will abort with an error.

## Convert a bot

Download the latest Release and extract it into your bot folder. Open a terminal there and replace bot.sb3 with the path to your Scratch (.sb3) file and replace bot-v5 with your desired output folder.

Windows

```powershell
./rlbot-scratch-migrator.exe "bot.sb3" "bot-v5"
```

Linux

```sh
./rlbot-scratch-migrator ./bot.sb3 ./bot-v5
```

The converter writes `project.sb3`, `bot.toml` and, when available, `loadout.toml`.

## Options and behavior

- You can give a `.cfg` instead. A matching adjacent `.sb3` is discovered automatically. Choose a config explicitly if more than one matches. Files referenced by the config must be under its folder.
- `--pretend-blue` rotates orange players into the blue perspective. `--actual-team` preserves their team. With no override, the converter follows the config and assumes false for a standalone project with no setting.
