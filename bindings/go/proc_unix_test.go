//go:build unix

package graphula_test

import (
	"context"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"

	graphula "github.com/graphula-io/graphula/bindings/go"
)

// TestClientTimeoutKillsProcessGroup runs a stand-in binary that starts a
// background child holding stdout open. Killing only the direct child would
// leave the pipe open and Wait blocked; the client must kill the whole process
// group, return context.DeadlineExceeded promptly, and leave no child behind.
//
// The helper is executed once before the timed call: the first exec of a
// freshly written script can exceed the client timeout on macOS, killing the
// helper before it records the background child's pid.
func TestClientTimeoutKillsProcessGroup(t *testing.T) {
	dir := t.TempDir()
	pidFile := filepath.Join(dir, "child.pid")
	script := filepath.Join(dir, "fake-graphula")
	body := "#!/bin/sh\n[ \"$1\" = warm ] && exit 0\nsleep 30 &\necho $! > '" + pidFile + ".tmp'\nmv '" + pidFile + ".tmp' '" + pidFile + "'\nsleep 30\n"
	if err := os.WriteFile(script, []byte(body), 0o755); err != nil {
		t.Fatalf("write helper: %v", err)
	}
	if err := exec.Command(script, "warm").Run(); err != nil {
		t.Fatalf("warm up helper: %v", err)
	}
	c, err := graphula.NewClient(
		graphula.WithBinary(script),
		graphula.WithTimeout(500*time.Millisecond),
	)
	if err != nil {
		t.Fatalf("NewClient: %v", err)
	}

	start := time.Now()
	_, err = c.Version(context.Background())
	elapsed := time.Since(start)
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("expected context.DeadlineExceeded, got %v", err)
	}
	if elapsed >= 2*time.Second {
		t.Fatalf("timeout took %v; the background child kept the pipe open", elapsed)
	}

	raw, err := os.ReadFile(pidFile)
	if err != nil {
		t.Fatalf("read child pid: %v", err)
	}
	pid, err := strconv.Atoi(strings.TrimSpace(string(raw)))
	if err != nil {
		t.Fatalf("parse child pid %q: %v", raw, err)
	}
	deadline := time.Now().Add(2 * time.Second)
	for {
		if err := syscall.Kill(pid, 0); errors.Is(err, syscall.ESRCH) {
			return
		}
		if time.Now().After(deadline) {
			_ = syscall.Kill(pid, syscall.SIGKILL)
			t.Fatalf("background child %d survived the timeout", pid)
		}
		time.Sleep(20 * time.Millisecond)
	}
}
