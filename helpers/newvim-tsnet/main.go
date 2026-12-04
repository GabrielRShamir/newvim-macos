// newvim-tsnet is NewVim's opt-in Tailscale node for machines without Tailscale installed.
// It embeds tailscale.com/tsnet, so it joins the tailnet as its own node with its own state.
//
//	newvim-tsnet [-state DIR] up                  start the node; print the login URL if needed
//	newvim-tsnet [-state DIR] status [--json]     print status in `tailscale status --json` shape
//	newvim-tsnet [-state DIR] proxy HOST PORT     pipe stdin/stdout to HOST:PORT (ssh ProxyCommand)
//
// Diagnostics go to stderr; stdout carries only the command's output.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"os"
	"path/filepath"
	"time"

	"tailscale.com/client/local"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/tsnet"
)

func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, "newvim-tsnet:", err)
		os.Exit(1)
	}
}

func run() error {
	configDir, _ := os.UserConfigDir()
	state := flag.String("state", filepath.Join(configDir, "newvim", "tsnet"), "node state directory")
	verbose := flag.Bool("v", false, "log tsnet internals to stderr")
	flag.Parse()
	args := flag.Args()
	// Validate before Start: starting the node contacts the coordination server.
	switch {
	case len(args) == 0:
		return errors.New("usage: newvim-tsnet [-state DIR] up | status [--json] | proxy HOST PORT")
	case args[0] == "proxy" && len(args) != 3:
		return errors.New("usage: newvim-tsnet proxy HOST PORT")
	case args[0] != "up" && args[0] != "status" && args[0] != "proxy":
		return fmt.Errorf("unknown command %q", args[0])
	}

	server := &tsnet.Server{
		Dir:      *state,
		Hostname: "newvim",
		Logf:     func(string, ...any) {},
		// tsnet prints the login URL through UserLogf; `up` prints it itself instead.
		UserLogf: func(string, ...any) {},
	}
	if *verbose {
		server.Logf = func(format string, a ...any) { fmt.Fprintf(os.Stderr, format+"\n", a...) }
	}
	defer server.Close()
	if err := server.Start(); err != nil {
		return err
	}
	client, err := server.LocalClient()
	if err != nil {
		return err
	}
	ctx := context.Background()

	switch args[0] {
	case "up":
		return up(ctx, client)
	case "status":
		return status(ctx, client)
	default:
		return proxy(ctx, server, client, args[1], args[2])
	}
}

// settled waits until the backend leaves its startup states, or 10 seconds pass.
func settled(ctx context.Context, client *local.Client) (*ipnstate.Status, error) {
	deadline := time.Now().Add(10 * time.Second)
	for {
		st, err := client.Status(ctx)
		if err != nil {
			return nil, err
		}
		switch st.BackendState {
		case "NoState", "Starting":
			if time.Now().Before(deadline) {
				time.Sleep(250 * time.Millisecond)
				continue
			}
		case "NeedsLogin":
			if st.AuthURL == "" && time.Now().Before(deadline) {
				time.Sleep(250 * time.Millisecond)
				continue
			}
		}
		return st, nil
	}
}

func status(ctx context.Context, client *local.Client) error {
	st, err := settled(ctx, client)
	if err != nil {
		return err
	}
	out, err := json.MarshalIndent(st, "", "  ")
	if err != nil {
		return err
	}
	_, err = fmt.Printf("%s\n", out)
	return err
}

func up(ctx context.Context, client *local.Client) error {
	printed := ""
	for {
		st, err := client.Status(ctx)
		if err != nil {
			return err
		}
		if st.BackendState == "Running" {
			fmt.Println("running")
			return nil
		}
		if st.AuthURL != "" && st.AuthURL != printed {
			printed = st.AuthURL
			fmt.Println(st.AuthURL)
		}
		time.Sleep(500 * time.Millisecond)
	}
}

func proxy(ctx context.Context, server *tsnet.Server, client *local.Client, host, port string) error {
	st, err := settled(ctx, client)
	if err != nil {
		return err
	}
	if st.BackendState != "Running" {
		return fmt.Errorf("node is %s; run `newvim-tsnet up` first", st.BackendState)
	}
	conn, err := server.Dial(ctx, "tcp", net.JoinHostPort(host, port))
	if err != nil {
		return err
	}
	defer conn.Close()
	go func() {
		io.Copy(conn, os.Stdin)
		// Half-close so the peer sees EOF while its reply still drains to stdout.
		if tcp, ok := conn.(interface{ CloseWrite() error }); ok {
			tcp.CloseWrite()
		}
	}()
	_, err = io.Copy(os.Stdout, conn)
	return err
}
