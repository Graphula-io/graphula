//go:build unix

package graphula

import (
	"context"
	"errors"
	"os"
	"os/exec"
	"testing"
)

// A Cancel that fires after the process group has already exited must report
// os.ErrProcessDone, which os/exec ignores, not ESRCH, which would turn a
// successful run into "exec: canceling Cmd: no such process".
func TestCancelAfterGroupExitReportsProcessDone(t *testing.T) {
	cmd := exec.CommandContext(context.Background(), "true")
	configureProcGroup(cmd)
	if err := cmd.Run(); err != nil {
		t.Fatalf("run: %v", err)
	}
	if err := cmd.Cancel(); !errors.Is(err, os.ErrProcessDone) {
		t.Fatalf("Cancel after exit = %v, want os.ErrProcessDone", err)
	}
}
