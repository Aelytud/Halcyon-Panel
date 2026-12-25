import { test } from 'node:test';
import assert from 'node:assert/strict';
import { primaryAddress, gamePort, type Server } from '../src/lib/types/halcyon.ts';

const server = {
  ports: [
    { name: 'rcon', exposure: 'internal', port: 25575 },
    { name: 'query', exposure: 'loadbalancer', port: 25564 },
    { name: 'game', exposure: 'loadbalancer', port: 25565, allocatedPort: 25601 }
  ],
  dnsSrvPort: 'game', dnsFqdn: 'play.example.com', publicTarget: 'wan.example.net'
} as Server;

test('the selected game port wins over a query port or internal RCON', () => {
  assert.equal(gamePort(server)?.name, 'game');
  assert.equal(primaryAddress(server), 'play.example.com:25601');
  assert.equal(primaryAddress({ ...server, dnsSrvService: 'minecraft' }), 'play.example.com');
});

test('without usable DNS only a public endpoint can be advertised', () => {
  assert.equal(primaryAddress({ ...server, dnsWarning: 'pending' }), 'wan.example.net:25601');
  assert.equal(primaryAddress({ ...server, dnsFqdn: null }), 'wan.example.net:25601');
  assert.equal(primaryAddress({ ...server, dnsFqdn: null, ports: [server.ports[0]!] }), null);
});
