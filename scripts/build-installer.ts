// Builds the WinDivvun installer from its two DLLs, with outto, which has to be
// on PATH:
//
//   deno run -A scripts/build-installer.ts \
//     --x64 <windivvun.dll for x86_64-pc-windows-msvc> \
//     --arm64 <windivvun.dll for aarch64-pc-windows-msvc> \
//     --output <installer.exe> [--version <version>] [--sign <command>]
//
// The version is Cargo.toml's unless one is given. The command signs a file,
// written as for `outto build --sign`, with #{file} where the file goes. It
// signs both DLLs, and outto signs the uninstaller and the installer with it.
// Without it nothing is signed.

type Options = {
  x64: string
  arm64: string
  output: string
  version?: string
  sign?: string
}

const OPTIONS = ["x64", "arm64", "output", "version", "sign"]

/** The machine types of a PE file's header. */
const MACHINES = { x64: 0x8664, arm64: 0xaa64 }

const root = new URL("../", import.meta.url)

function parseOptions(args: string[]): Options {
  const options: Record<string, string> = {}
  for (let i = 0; i < args.length; i += 2) {
    const name = args[i].replace(/^--/, "")
    if (!OPTIONS.includes(name) || args[i + 1] == null) {
      throw new Error(`Unknown option, or one with no value: ${args[i]}`)
    }
    options[name] = args[i + 1]
  }
  for (const name of ["x64", "arm64", "output"]) {
    if (!options[name]) throw new Error(`Missing --${name}`)
  }
  return options as Options
}

/** The machine the PE file `path` is for. */
async function machine(path: string): Promise<number> {
  const file = await Deno.readFile(path)
  const view = new DataView(file.buffer, file.byteOffset, file.byteLength)
  const header = view.getUint32(0x3c, true)
  if (view.getUint32(header) !== 0x50450000) {
    throw new Error(`${path} is not a DLL`)
  }
  return view.getUint16(header + 4, true)
}

async function run(command: string, args: string[]) {
  const { success, code } = await new Deno.Command(command, { args }).spawn()
    .status
  if (!success) throw new Error(`${command} failed (exit ${code})`)
}

/** Runs the signing command on `file`, the way outto runs it. */
async function sign(command: string, file: string) {
  const line = command.includes("#{file}")
    ? command.replaceAll("#{file}", file)
    : `${command} ${file}`
  const [shell, flag] = Deno.build.os === "windows"
    ? ["cmd", "/C"]
    : ["sh", "-c"]
  await run(shell, [flag, line])
}

async function cargoVersion(): Promise<string> {
  const cargo = await Deno.readTextFile(new URL("Cargo.toml", root))
  const version = /^version = "(.+)"$/m.exec(cargo)?.[1]
  if (!version) throw new Error("Cargo.toml has no version")
  return version
}

async function build(options: Options) {
  const version = options.version ?? await cargoVersion()
  const stage = await Deno.makeTempDir({ prefix: "windivvun-installer-" })
  try {
    for (const arch of ["x64", "arm64"] as const) {
      // One for the wrong machine would install, and never load.
      if (await machine(options[arch]) !== MACHINES[arch]) {
        throw new Error(`${options[arch]} is not for ${arch} Windows`)
      }
      await Deno.mkdir(`${stage}/${arch}`)
      const staged = `${stage}/${arch}/windivvun.dll`
      await Deno.copyFile(options[arch], staged)
      if (options.sign) await sign(options.sign, await Deno.realPath(staged))
    }

    const manifest = await Deno.readTextFile(
      new URL("installer/outto.toml", root),
    )
    const config = `${stage}/outto.toml`
    await Deno.writeTextFile(config, manifest.replaceAll("@VERSION@", version))

    await run("outto", [
      "build",
      "--config",
      config,
      "--source",
      stage,
      "--output",
      options.output,
      "--compress",
      "--compression-level",
      "19",
      ...(options.sign ? ["--sign", options.sign] : []),
    ])
    await Deno.stat(options.output)
    console.log(`Built ${options.output}, WinDivvun ${version}`)
  } finally {
    await Deno.remove(stage, { recursive: true })
  }
}

if (import.meta.main) await build(parseOptions(Deno.args))
