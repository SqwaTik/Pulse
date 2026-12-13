// SPDX-License-Identifier: GPL-3.0-or-later
// Built inside sing-box/experimental/libbox. Pulse is excluded from its own VPN,
// so this short-lived instance uses ordinary sockets and never opens a TUN.
package libbox

import (
	"context"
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

func (p *PulseProber) Delay(tag string) int32 {
	outbound, ok := p.instance.Outbound().Outbound(tag)
	if !ok {
		return -1
	}
	ctx, cancel := context.WithTimeout(p.ctx, 3*time.Second)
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
