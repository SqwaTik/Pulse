// SPDX-License-Identifier: GPL-3.0-or-later
// Built inside sing-box/experimental/libbox. Pulse is excluded from its own VPN,
// so this short-lived instance uses ordinary sockets and never opens a TUN.
package libbox

import (
	"context"
	"errors"
	"time"

	box "github.com/sagernet/sing-box"
	"github.com/sagernet/sing-box/adapter"
	"github.com/sagernet/sing-box/common/urltest"
	"github.com/sagernet/sing-box/option"
	tun "github.com/sagernet/sing-tun"
	"github.com/sagernet/sing/common/logger"
	"github.com/sagernet/sing/service"
)

type probePlatform struct{ platformInterfaceStub }
type probeMonitor struct{ interfaceMonitorStub }

func (*probePlatform) CreateDefaultInterfaceMonitor(logger.Logger) tun.DefaultInterfaceMonitor {
	return &probeMonitor{}
}
func (*probeMonitor) Start() error { return nil }
func (*probeMonitor) Close() error { return nil }

type PulseProber struct {
	instance *box.Box
	ctx      context.Context
	cancel   context.CancelFunc
}

func NewPulseProber(config string) (*PulseProber, error) {
	ctx, cancel := context.WithCancel(baseContext(nil))
	service.MustRegister[adapter.PlatformInterface](ctx, &probePlatform{})
	opts, err := parseConfig(ctx, config)
	if err != nil {
		cancel()
		return nil, err
	}
	opts.Inbounds = nil
	opts.Experimental = nil
	if opts.Route != nil {
		opts.Route.AutoDetectInterface = false
	}
	// Preserve group references without starting the automatic background test.
	for i, out := range opts.Outbounds {
		if group, ok := out.Options.(*option.URLTestOutboundOptions); ok {
			opts.Outbounds[i].Type = "selector"
			opts.Outbounds[i].Options = &option.SelectorOutboundOptions{Outbounds: group.Outbounds}
		}
	}
	b, err := box.New(box.Options{Context: ctx, Options: opts})
	if err != nil {
		cancel()
		return nil, err
	}
	if err = b.Start(); err != nil {
		cancel()
		return nil, err
	}
	return &PulseProber{b, ctx, cancel}, nil
}

func (p *PulseProber) Delay(tag string, timeout int32) int32 {
	outbound, ok := p.instance.Outbound().Outbound(tag)
	if !ok {
		return -1
	}
	ctx, cancel := context.WithTimeout(p.ctx, time.Duration(timeout)*time.Millisecond)
	defer cancel()
	ms, err := urltest.URLTest(ctx, "https://www.gstatic.com/generate_204", outbound)
	if err != nil {
		return -1
	}
	return int32(ms)
}

func (p *PulseProber) Close() {
	p.cancel()
	p.instance.Close()
}

// Check the running selector, including its current automatic choice.
func (s *CommandServer) PulseCheck(fallback bool) error {
	instance := s.StartedService.Instance()
	if instance == nil {
		return errors.New("inactive")
	}
	out, ok := instance.Box().Outbound().Outbound("proxy")
	if !ok {
		return errors.New("selector")
	}
	target := "https://www.gstatic.com/generate_204"
	if fallback {
		target = "https://cp.cloudflare.com/generate_204"
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	_, err := urltest.URLTest(ctx, target, out)
	return err
}

func (s *CommandServer) PulseSelect(tag string) bool {
	instance := s.StartedService.Instance()
	if instance == nil {
		return false
	}
	out, _ := instance.Box().Outbound().Outbound("proxy")
	selector, ok := out.(interface{ SelectOutbound(string) bool })
	return ok && selector.SelectOutbound(tag)
}

func (s *CommandServer) PulseCurrent() string {
	instance := s.StartedService.Instance()
	if instance == nil {
		return ""
	}
	tag := "proxy"
	for tag == "proxy" || tag == "auto" {
		out, _ := instance.Box().Outbound().Outbound(tag)
		group, ok := out.(interface{ Now() string })
		if !ok {
			return ""
		}
		next := group.Now()
		if next == tag {
			return ""
		}
		tag = next
	}
	return tag
}
