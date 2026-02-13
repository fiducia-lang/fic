import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
} from "vscode-languageclient/node";

let client: LanguageClient | undefined;

export function activate(context: vscode.ExtensionContext) {
  const config = vscode.workspace.getConfiguration("fiducia");
  const serverPath = config.get<string>("serverPath", "fic");

  const serverOptions: ServerOptions = {
    command: serverPath,
    args: ["--lsp"],
  };

  const clientOptions: LanguageClientOptions = {
    documentSelector: [
      { scheme: "file", language: "fiducia-system" },
      { scheme: "file", language: "fiducia-program" },
    ],
  };

  client = new LanguageClient(
    "fiducia",
    "Fiducia Language Server",
    serverOptions,
    clientOptions
  );

  client.start();
}

export function deactivate(): Thenable<void> | undefined {
  return client?.stop();
}
