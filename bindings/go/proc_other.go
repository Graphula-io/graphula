//go:build !unix

package graphula

import "os/exec"

func configureProcGroup(_ *exec.Cmd) {}
