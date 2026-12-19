import '../../../../docs/design/universal-language-v2-ios/universal.css';
import { mount } from 'svelte';
import App from './App.svelte';

import SignIn from './SignIn.svelte';

mount(document.documentElement.dataset.session ? SignIn : App, { target: document.getElementById('app') });
