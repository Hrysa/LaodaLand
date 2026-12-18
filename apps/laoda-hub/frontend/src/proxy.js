import '../../../../docs/design/universal-language-v2-ios/universal.css';
import { mount } from 'svelte';
import Proxy from './features/proxy/Proxy.svelte';

mount(Proxy, { target: document.getElementById('app') });
