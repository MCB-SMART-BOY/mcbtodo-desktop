# Validate Cargo's resolved host graph, including transitive features.
def require($ok; $message): if $ok then . else error($message) end;

.resolve.root as $root |
(.packages[] | select(.id == $root)) as $app |
require(.workspace_members == [$root] and $app.name == "mcbtodo-desktop";
        "expected a standalone desktop") |
require(($app.metadata.mcbtodo | has("workspace-ipc") | not);
        "workspace IPC must come from the linked SDK") |
require(all(.packages[] | select(.id != $root);
            .source == "registry+https://github.com/rust-lang/crates.io-index");
        "expected crates.io packages only") |

[.packages[] | select(.name == "mcbtodo-client")] as $clients |
[$app.dependencies[] | select(.name | startswith("mcbtodo"))] as $direct |
require(($clients | length) == 1 and ($direct | length) == 1 and $direct[0].name == "mcbtodo-client";
        "desktop must use only the client SDK") |
$clients[0] as $sdk |
require(($app.version | split(".")[:2]) == ($sdk.version | split(".")[:2]);
        "Desktop and SDK must share major and minor versions") |
require($direct[0].req == ("=" + $sdk.version) and $direct[0].kind == null and
        $direct[0].uses_default_features == false;
        "pin the SDK exactly without defaults") |
["host", "interactive", "markdown", "native-agent"] as $features |
require([.resolve.nodes[] | select(.id == $sdk.id) | .features | sort] == [$features];
        "unexpected resolved SDK features") |

# The SDK version evolves separately from the protocol and runtime libraries.
[.packages[] | select(.id != $root and .id != $sdk.id and (.name | startswith("mcbtodo")))] as $libs |
require(([$libs[].name] | sort) == ["mcbtodo-domain", "mcbtodo-platform", "mcbtodo-ports",
                                    "mcbtodo-protocol", "mcbtodo-workflow"];
        "unexpected first-party dependencies in desktop") |
($libs[] | select(.name == "mcbtodo-protocol")) as $protocol |
require(all($libs[]; .version == $protocol.version); "mixed workspace library versions") |
{version: $app.version, sdk: $sdk.version, core: $protocol.version}
